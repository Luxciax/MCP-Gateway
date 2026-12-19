use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Result, anyhow, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use gateway_core::new_prefixed_id as id;
use rand::{RngCore, rngs::OsRng};
use rusqlite::TransactionBehavior;
pub use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use zeroize::Zeroizing;
#[cfg(windows)]
mod keys;
#[cfg(windows)]
pub use keys::DpapiKeyStore;
pub mod auth;
pub mod config;
pub mod plans;
const INIT: &str = include_str!("../../../migrations/0001_init.sql");
pub fn opaque() -> String {
    let mut b = [0; 32];
    OsRng.fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}
pub fn hash(v: &str) -> String {
    format!("{:x}", Sha256::digest(v.as_bytes()))
}
pub trait KeyStore: Send + Sync {
    fn load_or_create(&self, dir: &Path, existing: bool) -> Result<[u8; 32]>;
    fn protection(&self) -> &'static str { "custom" }
}
pub struct LocalKey;
impl KeyStore for LocalKey {
    fn protection(&self) -> &'static str { "plaintext" }
    fn load_or_create(&self, dir: &Path, existing: bool) -> Result<[u8; 32]> {
        let path = dir.join("master.key");
        if path.exists() {
            return fs::read(path)?
                .try_into()
                .map_err(|_| anyhow!("invalid key length"));
        }
        ensure!(!existing, "missing master key");
        let mut b = [0; 32];
        OsRng.fill_bytes(&mut b);
        let mut f = fs::File::create_new(path)?;
        f.write_all(&b)?;
        f.sync_all()?;
        Ok(b)
    }
}
#[derive(Clone)]
pub struct Store {
    db: Arc<Mutex<Connection>>,
    key: Arc<Zeroizing<[u8; 32]>>,
    dir: PathBuf,
    pub protection: &'static str,
    kdf: Arc<tokio::sync::Semaphore>,
}
impl Store {
    pub async fn open(path: impl Into<PathBuf>) -> Result<Self> {
        #[cfg(windows)]
        let keys = DpapiKeyStore;
        #[cfg(not(windows))]
        let keys = LocalKey;
        Self::open_with(path.into(), keys).await
    }
    pub async fn open_with(dir: PathBuf, keys: impl KeyStore + 'static) -> Result<Self> {
        tokio::task::spawn_blocking(move||{
 fs::create_dir_all(&dir)?;
 let path=dir.join("gateway.db");
 let key=Zeroizing::new(keys.load_or_create(&dir,path.try_exists()?)?);
 let mut c=Connection::open(path)?;
 c.busy_timeout(Duration::from_secs(5))?;
 c.execute_batch("PRAGMA journal_mode=WAL;PRAGMA foreign_keys=ON;PRAGMA synchronous=FULL;PRAGMA temp_store=MEMORY;")?;
 let tx=c.transaction_with_behavior(TransactionBehavior::Immediate)?;
 tx.execute_batch(INIT)?;
 let sum=hash(&INIT.replace("\r\n","\n"));
 tx.execute("INSERT OR IGNORE INTO schema_migrations VALUES(1,'0001_init',?1,strftime('%FT%TZ','now'))",[&sum])?;
 ensure!(tx.query_row("SELECT checksum FROM schema_migrations WHERE version=1",[],|r|r.get::<_,String>(0))?==sum,"migration checksum mismatch");
 tx.execute_batch("CREATE TABLE IF NOT EXISTS consent_requests(
 nonce_hash TEXT PRIMARY KEY,csrf_hash TEXT NOT NULL,issuer_id TEXT NOT NULL,
 client_id TEXT NOT NULL,redirect TEXT NOT NULL,resource TEXT NOT NULL,challenge TEXT NOT NULL,
 state TEXT,scope TEXT NOT NULL,revision INTEGER NOT NULL,expires_at TEXT NOT NULL);
 CREATE INDEX IF NOT EXISTS client_expiry ON oauth_clients(expires_at);
 CREATE INDEX IF NOT EXISTS tokens_by_family ON oauth_access_tokens(family_id);
 CREATE INDEX IF NOT EXISTS consent_expiry ON consent_requests(expires_at);")?;
 tx.commit()?;
 Ok(Self{db:Arc::new(Mutex::new(c)),dir,protection:keys.protection(),key:Arc::new(key),kdf:Arc::new(tokio::sync::Semaphore::new(2))})
 }).await?
    }
    pub async fn tx<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let mut c = db.lock().map_err(|_| anyhow!("storage unavailable"))?;
            let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let v = f(&tx)?;
            tx.commit()?;
            Ok(v)
        })
        .await?
    }
    pub async fn backup(&self, to: PathBuf) -> Result<()> {
        let db = self.db.clone();
        tokio::task::spawn_blocking(move || {
            let c = db.lock().map_err(|_| anyhow!("storage unavailable"))?;
            ensure!(!to.exists());
            c.execute(
                "VACUUM INTO ?1",
                [to.to_str().ok_or(anyhow!("invalid path"))?],
            )?;
            Ok(())
        })
        .await?
    }
    pub fn has_plaintext_key(&self) -> bool {
        self.dir.join("master.key").try_exists().unwrap_or(true)
    }
    pub async fn create_backup(&self) -> Result<gateway_api::BackupCreateResponse> {
        let dir = self.dir.join("backups");
        tokio::fs::create_dir_all(&dir).await?;
        ensure!(tokio::fs::canonicalize(&dir).await?.parent()
            == Some(tokio::fs::canonicalize(&self.dir).await?.as_path()));
        let file = format!("{}.db", id("snapshot"));
        let path = dir.join(&file);
        self.backup(path.clone()).await?;
        Ok(gateway_api::BackupCreateResponse {
            path: format!("backups/{file}"),
            size_bytes: tokio::fs::metadata(path).await?.len(),
        })
    }
    /// Invoke before serving a restored database, including same-account restores.
    pub async fn revoke_after_restore(&self) -> Result<()> {
        self.tx(Self::invalidate_snapshot).await
    }
    fn invalidate_snapshot(c: &Connection) -> Result<()> {
        c.execute_batch("
                UPDATE oauth_token_families SET revoked_at=strftime('%FT%TZ','now') WHERE revoked_at IS NULL;
                UPDATE oauth_access_tokens SET revoked_at=strftime('%FT%TZ','now') WHERE revoked_at IS NULL;
                UPDATE oauth_codes SET used_at=strftime('%FT%TZ','now') WHERE used_at IS NULL;
                UPDATE consent_requests SET expires_at=strftime('%FT%TZ','now');
                UPDATE change_plans SET expires_at=strftime('%FT%TZ','now') WHERE applied_at IS NULL;
            ")?;
        audit(c, "restore.revoke", "oauth")
    }
    pub fn seal(&self, c: &Connection, secret: &str) -> Result<String> {
        ensure!(
            !secret.is_empty()
                && secret.len() <= 8192
                && secret.bytes().all(|b| b.is_ascii_graphic())
        );
        let key = id("sec");
        let mut nonce = [0; 12];
        OsRng.fill_bytes(&mut nonce);
        let bytes = Aes256Gcm::new((&**self.key).into())
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: secret.as_bytes(),
                    aad: key.as_bytes(),
                },
            )
            .map_err(|_| anyhow!("encryption failed"))?;
        c.execute("INSERT INTO secrets VALUES(?,'upstream_bearer',?,?,1,strftime('%FT%TZ','now'),strftime('%FT%TZ','now'))",params![key,bytes,nonce])?;
        Ok(key)
    }
    pub async fn bearer(&self, key: String) -> Result<String> {
        let cipher = Aes256Gcm::new((&**self.key).into());
        self.tx(move|c|{
 let (b,n):(Vec<u8>,Vec<u8>)=c.query_row("SELECT ciphertext,nonce FROM secrets WHERE id=? AND kind='upstream_bearer' AND key_version=1",[&key],|r|Ok((r.get(0)?,r.get(1)?)))?;
 ensure!(n.len()==12);
 let bytes=cipher.decrypt(Nonce::from_slice(&n),Payload{msg:&b,aad:key.as_bytes()}).map_err(|_|anyhow!("decryption failed"))?;
 Ok(String::from_utf8(bytes).map_err(|_|anyhow!("invalid credential"))?)
 }).await
    }
    pub async fn init_owner(&self, name: String, password: String) -> Result<()> {
        ensure!((12..=512).contains(&password.len()) && !name.trim().is_empty());
        let permit = self.kdf.clone().try_acquire_owned()?;
        let phc = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            Argon2::default()
                .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
                .map(|s| s.to_string())
                .map_err(|_| anyhow!("hash failed"))
        })
        .await??;
        self.tx(move|c|{
 c.execute("INSERT INTO owners VALUES('owner',?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now'),NULL)",[name,phc])?;
 audit(c,"owner.init","owner")
 }).await
    }
    pub async fn verify(&self, password: String) -> Result<()> {
        let password = Zeroizing::new(password);
        ensure!(password.len() <= 512);
        let permit = self.kdf.clone().try_acquire_owned()?;
        let phc: String = self
            .tx(|c| {
                Ok(c.query_row(
                    "SELECT password_hash FROM owners WHERE id='owner' AND disabled_at IS NULL",
                    [],
                    |r| r.get(0),
                )?)
            })
            .await?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let parsed = PasswordHash::new(&phc).map_err(|_| anyhow!("owner unavailable"))?;
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .map_err(|_| anyhow!("invalid password"))
        })
        .await?
    }
}
pub fn audit(c: &Connection, action: &str, target: &str) -> Result<()> {
    c.execute("INSERT INTO audit_events(id,actor,action,target,outcome,created_at) VALUES(?,'gateway',?,?,'ok',strftime('%FT%TZ','now'))",params![id("evt"),action,target])?;
    Ok(())
}
