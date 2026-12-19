use super::*;
use serde_json::{Value, json};
pub fn register(
    c: &Connection,
    issuer: &str,
    name: &str,
    method: &str,
    uris: &[String],
    manual: bool,
) -> Result<Value> {
    c.execute("DELETE FROM oauth_clients WHERE expires_at<=strftime('%FT%TZ','now') AND registration_source='dcr' AND NOT EXISTS(SELECT 1 FROM oauth_grants WHERE client_id=oauth_clients.id)",[])?;
    if !manual {
        let (recent,total):(usize,usize)=c.query_row("SELECT count(*) FILTER(WHERE created_at>strftime('%FT%TZ','now','-1 minute')),count(expires_at) FROM oauth_clients WHERE issuer_id=? AND registration_source='dcr'",[issuer],|r|Ok((r.get(0)?,r.get(1)?)))?;
        ensure!(recent < 20 && total < 1000, "rate_limit");
    }
    let cid = opaque();
    let secret = (method != "none").then(opaque);
    c.execute("INSERT INTO oauth_clients(id,issuer_id,client_name,auth_method,secret_hash,registration_source,created_at,expires_at) VALUES(?,?,?,?,?,?,strftime('%FT%TZ','now'),iif(?,NULL,strftime('%FT%TZ','now','+1 day')))",params![cid,issuer,name,method,secret.as_deref().map(hash),if manual{"preregistered"}else{"dcr"},manual])?;
    for uri in uris {
        c.execute(
            "INSERT INTO oauth_redirect_uris VALUES(?,?)",
            params![cid, uri],
        )?;
    }
    let mut out = json!({"client_id":cid,"client_name":name,"redirect_uris":uris,"token_endpoint_auth_method":method,"response_types":["code"],"grant_types":["authorization_code","refresh_token"]});
    if let Some(s) = secret {
        out["client_secret"] = json!(s);
        out["client_secret_expires_at"] = json!(0);
    }
    Ok(out)
}
pub fn revoke_family(c: &Connection, family: &str, replay: bool) -> Result<()> {
    c.execute("UPDATE oauth_token_families SET revoked_at=strftime('%FT%TZ','now'),compromised_at=iif(?,strftime('%FT%TZ','now'),compromised_at) WHERE id=?",params![replay,family])?;
    c.execute(
        "UPDATE oauth_access_tokens SET revoked_at=strftime('%FT%TZ','now') WHERE family_id=?",
        [family],
    )?;
    Ok(())
}
pub fn revoke_grant(c: &Connection, grant: &str) -> Result<()> {
    ensure!(c.execute("UPDATE oauth_grants SET status='revoked',revoked_at=strftime('%FT%TZ','now') WHERE id=? AND status='active'",[grant])?==1);
    c.execute(
        "UPDATE oauth_token_families SET revoked_at=strftime('%FT%TZ','now') WHERE grant_id=?",
        [grant],
    )?;
    c.execute(
        "UPDATE oauth_access_tokens SET revoked_at=strftime('%FT%TZ','now') WHERE grant_id=?",
        [grant],
    )?;
    Ok(())
}
pub fn revoke(c: &Connection, client: &str, token: &str) -> Result<Option<String>> {
    let grant=c.query_row("SELECT g.id FROM oauth_grants g JOIN oauth_token_families f ON g.id=f.grant_id WHERE g.client_id=?1 AND g.status='active' AND (f.id IN (SELECT family_id FROM oauth_access_tokens WHERE token_hash=?2) OR f.id IN (SELECT family_id FROM oauth_refresh_tokens WHERE token_hash=?2))",params![client,hash(token)],|r|r.get::<_,String>(0)).optional()?;
    if let Some(g) = &grant {
        revoke_grant(c, g)?;
        audit(c, "oauth.revoke", g)?;
    }
    Ok(grant)
}
/// Lifetimes are in seconds. SQLite clamps rolling expiry to the absolute deadline.
#[derive(Clone, Copy)]
pub struct Lifetimes {
    pub code: u32,
    pub access: u32,
    pub idle: u32,
    pub absolute: u32,
}
impl Default for Lifetimes {
    fn default() -> Self {
        Self {
            code: 180,
            access: 1800,
            idle: 30 * 86400,
            absolute: 90 * 86400,
        }
    }
}
impl Lifetimes {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=600).contains(&self.code)
                && self.access > 0
                && self.access <= self.idle
                && self.idle <= self.absolute
        );
        Ok(())
    }
}
pub enum Exchange {
    Issued(Value),
    Replay(String),
}
pub enum Proof<'a> {
    Code {
        code: &'a str,
        redirect: &'a str,
        challenge: &'a str,
    },
    Refresh(&'a str),
}
pub fn exchange(
    c: &Connection,
    issuer: &str,
    client: &str,
    resource: &str,
    proof: Proof,
    ttl: Lifetimes,
) -> Result<Exchange> {
    ttl.validate()?;
    let (grant, family, generation, old) = match proof {
        Proof::Code {
            code,
            redirect,
            challenge,
        } => {
            let g:String=c.query_row("UPDATE oauth_codes SET used_at=strftime('%FT%TZ','now') WHERE code_hash=? AND client_id=? AND resource_uri=? AND redirect_uri=? AND pkce_challenge=? AND pkce_method='S256' AND used_at IS NULL AND expires_at>strftime('%FT%TZ','now') RETURNING grant_id",params![hash(code),client,resource,redirect,challenge],|r|r.get(0))?;
            let family = id("fam");
            c.execute("INSERT INTO oauth_token_families(id,grant_id,created_at,idle_expires_at,absolute_expires_at) VALUES(?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now',?||' seconds'),strftime('%FT%TZ','now',?||' seconds'))",params![family,g,ttl.idle,ttl.absolute])?;
            (g, family, 0, None)
        }
        Proof::Refresh(raw) => {
            let old = hash(raw);
            let (g,family,n,used):(String,String,i64,bool)=c.query_row("SELECT g.id,f.id,t.generation,t.used_at IS NOT NULL FROM oauth_refresh_tokens t JOIN oauth_token_families f ON t.family_id=f.id JOIN oauth_grants g ON g.id=f.grant_id WHERE t.token_hash=? AND g.client_id=? AND f.revoked_at IS NULL",params![old,client],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            // Return a committed outcome. Returning Err here would roll back the revocation.
            if used {
                revoke_family(c, &family, true)?;
                audit(c, "oauth.refresh.replay", &g)?;
                return Ok(Exchange::Replay(g));
            }
            ensure!(c.execute("UPDATE oauth_refresh_tokens SET used_at=strftime('%FT%TZ','now') WHERE token_hash=? AND used_at IS NULL AND expires_at>strftime('%FT%TZ','now')",[&old])?==1);
            ensure!(c.execute("UPDATE oauth_token_families SET idle_expires_at=min(absolute_expires_at,strftime('%FT%TZ','now',?||' seconds')) WHERE id=? AND revoked_at IS NULL AND min(idle_expires_at,absolute_expires_at)>strftime('%FT%TZ','now')",params![ttl.idle,family])?==1);
            (g, family, n + 1, Some(old))
        }
    };
    let (scope,offline):(String,bool)=c.query_row("SELECT g.scope,g.offline_access FROM oauth_grants g JOIN routes r ON g.route_id=r.id JOIN projects p ON p.id=r.project_id JOIN owners o ON o.id=g.owner_id WHERE g.id=? AND g.client_id=? AND g.status='active' AND r.issuer_id=? AND r.resource_uri=? AND r.published AND p.enabled AND o.disabled_at IS NULL",params![grant,client,issuer,resource],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let access = opaque();
    let refresh = opaque();
    let rh = hash(&refresh);
    let mut out =
        json!({"token_type":"Bearer","access_token":access,"expires_in":ttl.access,"scope":scope});
    if offline {
        c.execute("INSERT INTO oauth_refresh_tokens(token_hash,family_id,generation,created_at,expires_at) SELECT ?,id,?,strftime('%FT%TZ','now'),idle_expires_at FROM oauth_token_families WHERE id=?",params![rh,generation,family])?;
        if let Some(old) = old {
            c.execute(
                "UPDATE oauth_refresh_tokens SET replaced_by=? WHERE token_hash=?",
                params![rh, old],
            )?;
        }
        out["refresh_token"] = json!(refresh);
    }
    c.execute("INSERT INTO oauth_access_tokens(token_hash,grant_id,family_id,resource_uri,scope,created_at,expires_at) VALUES(?,?,?,?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now',?||' seconds'))",params![hash(&access),grant,family,resource,scope,ttl.access])?;
    c.execute(
        "UPDATE oauth_grants SET last_used_at=strftime('%FT%TZ','now') WHERE id=?",
        [&grant],
    )?;
    Ok(Exchange::Issued(out))
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub grant: String,
    pub client: String,
}
pub fn validate(c: &Connection, t: &config::Target, token: &str) -> Result<Principal> {
    Ok(c.query_row("SELECT g.id,g.client_id FROM oauth_access_tokens a JOIN oauth_token_families f ON f.id=a.family_id AND f.grant_id=a.grant_id JOIN oauth_grants g ON g.id=a.grant_id JOIN owners o ON o.id=g.owner_id JOIN oauth_clients b ON b.id=g.client_id JOIN routes r ON r.id=g.route_id JOIN projects p ON p.id=r.project_id JOIN issuers i ON i.id=r.issuer_id WHERE a.token_hash=? AND a.revoked_at IS NULL AND a.expires_at>strftime('%FT%TZ','now') AND f.revoked_at IS NULL AND f.absolute_expires_at>strftime('%FT%TZ','now') AND g.status='active' AND b.status='registered' AND o.disabled_at IS NULL AND b.issuer_id=i.id AND i.id=? AND i.enabled AND r.id=? AND r.published AND p.enabled AND p.revision=? AND r.resource_uri=a.resource_uri AND a.resource_uri=?",params![hash(token),t.issuer.id,t.route.id,t.revision,t.route.resource_uri],|r|Ok(Principal{grant:r.get(0)?,client:r.get(1)?}))?)
}
