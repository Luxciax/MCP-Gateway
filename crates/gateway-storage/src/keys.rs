use super::*;
use argon2::{Algorithm, Params, Version};
use serde::{Deserialize, Serialize};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
use zeroize::Zeroize;

const FILE: &str = "master.key.dpapi";
const PROFILE: &str = "argon2id-v19-m65536-t3-p1";
const CIPHER: &str = "AES-256-GCM";
const AAD: &[u8] = b"McpGateway/recovery/1/argon2id-v19-m65536-t3-p1/AES-256-GCM";

pub struct DpapiKeyStore;

fn dpapi(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    let data = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // Current user scope binds the blob to the console or virtual service account.
    unsafe {
        let ok = if protect {
            CryptProtectData(&data, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&data, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 { return Err(std::io::Error::last_os_error().into()); }
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let copy = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(copy)
    }
}

fn persist(dir: &Path, key: &[u8]) -> Result<()> {
    ensure!(key.len() == 32);
    let wrapped = dpapi(key, true)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&wrapped)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(dir.join(FILE))?;
    Ok(())
}

impl KeyStore for DpapiKeyStore {
    fn protection(&self) -> &'static str { "dpapi-current-user" }
    fn load_or_create(&self, dir: &Path, existing: bool) -> Result<[u8; 32]> {
        let path = dir.join(FILE);
        if path.try_exists()? {
            let key = dpapi(&fs::read(path)?, false)?;
            return Ok(key.as_slice().try_into()?);
        }
        let legacy = dir.join("master.key");
        let mut key = Zeroizing::new([0; 32]);
        if legacy.try_exists()? {
            let old = Zeroizing::new(fs::read(legacy)?);
            ensure!(old.len() == 32, "invalid legacy key");
            key.copy_from_slice(&old);
        } else {
            ensure!(!existing, "missing master key");
            OsRng.fill_bytes(&mut *key);
        }
        persist(dir, &*key)?;
        Ok(*key)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    version: u32,
    kdf: String,
    cipher: String,
    salt: String,
    nonce: String,
    ciphertext: String,
    checksum_sha256: String,
}

fn wrapping_cipher(password: &str, salt: &[u8]) -> Result<Aes256Gcm> {
    ensure!((12..=512).contains(&password.len()) && salt.len() == 16);
    let params = Params::new(65536, 3, 1, Some(32)).map_err(|_| anyhow!("invalid profile"))?;
    let mut kek = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut *kek)
        .map_err(|_| anyhow!("recovery derivation failed"))?;
    Ok(Aes256Gcm::new((&*kek).into()))
}

impl Store {
    pub async fn export_recovery(&self, owner: String, password: String) -> Result<gateway_api::RecoveryExportResponse> {
        let password = Zeroizing::new(password);
        self.verify(owner).await?;
        let key = self.key.clone();
        let permit = self.kdf.clone().try_acquire_owned()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let mut salt = [0; 16];
            let mut nonce = [0; 12];
            OsRng.fill_bytes(&mut salt);
            OsRng.fill_bytes(&mut nonce);
            let encrypted = wrapping_cipher(&password, &salt)?
                .encrypt(Nonce::from_slice(&nonce), Payload { msg: &**key, aad: AAD })
                .map_err(|_| anyhow!("recovery encryption failed"))?;
            let ciphertext = URL_SAFE_NO_PAD.encode(encrypted);
            let package = Package {
                version: 1, kdf: PROFILE.into(), cipher: CIPHER.into(),
                salt: URL_SAFE_NO_PAD.encode(salt), nonce: URL_SAFE_NO_PAD.encode(nonce),
                checksum_sha256: hash(&ciphertext), ciphertext,
            };
            Ok(gateway_api::RecoveryExportResponse { package: serde_json::to_value(package)? })
        }).await?
    }

    /// Offline only. Stage gateway.db without any key files under the destination identity.
    pub async fn import_recovery(dir: PathBuf, package: serde_json::Value, password: String) -> Result<Self> {
        let password = Zeroizing::new(password);
        let dir = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
            ensure!(dir.join("gateway.db").is_file() && !dir.join(FILE).try_exists()?
                && !dir.join("master.key").try_exists()?);
            let p: Package = serde_json::from_value(package)?;
            ensure!(p.version == 1 && p.kdf == PROFILE && p.cipher == CIPHER
                && p.checksum_sha256 == hash(&p.ciphertext));
            let salt = URL_SAFE_NO_PAD.decode(p.salt)?;
            let nonce = URL_SAFE_NO_PAD.decode(p.nonce)?;
            let bytes = URL_SAFE_NO_PAD.decode(p.ciphertext)?;
            ensure!(nonce.len() == 12 && bytes.len() == 48);
            let key = Zeroizing::new(wrapping_cipher(&password, &salt)?
                .decrypt(Nonce::from_slice(&nonce), Payload { msg: &bytes, aad: AAD })
                .map_err(|_| anyhow!("invalid recovery package or passphrase"))?);
            // Authenticate the restored credentials before installing a new wrapper.
            let mut db = Connection::open_with_flags(dir.join("gateway.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| anyhow!("invalid key"))?;
            let mut stmt = tx.prepare("SELECT id,nonce,ciphertext FROM secrets")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let nonce: Vec<u8> = row.get(1)?;
                ensure!(nonce.len() == 12);
                let mut plaintext = cipher.decrypt(Nonce::from_slice(&nonce), Payload {
                    msg: &row.get::<_, Vec<u8>>(2)?, aad: row.get::<_, String>(0)?.as_bytes(),
                }).map_err(|_| anyhow!("snapshot key mismatch"))?;
                plaintext.zeroize();
            }
            drop(rows);
            drop(stmt);
            // A crash must never leave a startable database with revived tokens.
            Self::invalidate_snapshot(&tx)?;
            tx.commit()?;
            persist(&dir, &key)?;
            Ok(dir)
        }).await??;
        Self::open(dir).await
    }
}
