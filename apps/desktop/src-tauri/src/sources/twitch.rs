use super::{games, http, Proxy, Url, Value};
use keyring::{Entry, Error::NoEntry};
use serde::{Deserialize, Serialize};
use std::{sync::Mutex, time::{Duration, Instant}};

const CREDENTIAL_ERROR: &str = "无法访问 Windows 凭据管理器";
const NEEDS_KEYS: &str = "请在「设置 → 数据源管理 → IGDB 齿轮」保存 Twitch Client ID 和 Secret";
const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
const GAMES_URL: &str = "https://api.igdb.com/v4/games";

#[derive(Serialize, Deserialize)]
struct Credentials { client_id: String, client_secret: String, revision: String }

struct Token { revision: String, value: String, expires: Instant }
static TOKEN: Mutex<Option<Token>> = Mutex::new(None);

fn entry(plugin: &str) -> Result<Entry,String> {
    if !games::package(plugin).is_some_and(|package| package.auth == "twitch") {
        return Err("此插件不支持 Twitch 凭据".into());
    }
    Entry::new("Afterglow.StorePlugin",plugin).map_err(|_| CREDENTIAL_ERROR.into())
}

#[derive(Debug)]
enum ReadError { Corrupt, Unavailable }

impl From<ReadError> for String {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Corrupt => "Twitch 凭据已损坏，请在「设置 → 数据源管理 → IGDB 齿轮」替换或清除凭据",
            ReadError::Unavailable => CREDENTIAL_ERROR,
        }.into()
    }
}

fn read(entry: &Entry) -> Result<Option<Credentials>, ReadError> {
    match entry.get_password() {
        Ok(value) => serde_json::from_str::<Credentials>(&value).ok()
            .filter(|pair| safe_field(&pair.client_id) && safe_field(&pair.client_secret))
            .map(Some).ok_or(ReadError::Corrupt),
        Err(NoEntry) => Ok(None),
        Err(keyring::Error::BadEncoding(_)) => Err(ReadError::Corrupt),
        Err(_) => Err(ReadError::Unavailable),
    }
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CredentialStatus { Missing, Configured, Corrupt }

fn credential_status(result: Result<Option<Credentials>, ReadError>) -> Result<CredentialStatus, String> {
    match result {
        Ok(None) => Ok(CredentialStatus::Missing),
        Ok(Some(_)) => Ok(CredentialStatus::Configured),
        Err(ReadError::Corrupt) => Ok(CredentialStatus::Corrupt),
        Err(error) => Err(error.into()),
    }
}

fn safe_field(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn save(entry: &Entry, client_id: String, client_secret: String) -> Result<(),String> {
    if !safe_field(&client_id) || !safe_field(&client_secret) {return Err("请完整填写有效的 Twitch Client ID 和 Secret".into());}
    let pair = Credentials {client_id,client_secret,revision:uuid::Uuid::new_v4().to_string()};
    entry.set_password(&serde_json::to_string(&pair).map_err(|_| CREDENTIAL_ERROR)?).map_err(|_| CREDENTIAL_ERROR.into())
}

fn clear(entry: &Entry) -> Result<(),String> {
    match entry.delete_credential() {Ok(()) | Err(NoEntry) => Ok(()), Err(_) => Err(CREDENTIAL_ERROR.into())}
}

#[tauri::command]
pub(crate) fn plugin_credential_status(plugin_id: String) -> Result<CredentialStatus,String> {
    credential_status(read(&entry(&plugin_id)?))
}

#[tauri::command]
pub(crate) async fn save_plugin_credentials(plugin_id: String, client_id: String, client_secret: String) -> Result<(),String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut cache = TOKEN.lock().map_err(|_| CREDENTIAL_ERROR)?;
        save(&entry(&plugin_id)?,client_id,client_secret)?;
        *cache = None;
        Ok(())
    }).await.map_err(|_| CREDENTIAL_ERROR)?
}

#[tauri::command]
pub(crate) async fn clear_plugin_credentials(plugin_id: String) -> Result<(),String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut cache = TOKEN.lock().map_err(|_| CREDENTIAL_ERROR)?;
        clear(&entry(&plugin_id)?)?;
        *cache = None;
        Ok(())
    }).await.map_err(|_| CREDENTIAL_ERROR)?
}

fn access_token(pair: &Credentials, cache: &mut Option<Token>, post: &mut impl FnMut(&str, &[u8], &str) -> Result<Vec<u8>,String>) -> Result<String,String> {
    if let Some(token) = cache.as_ref().filter(|token| token.revision == pair.revision && token.expires > Instant::now()) {
        return Ok(token.value.clone());
    }
    let body = form_urlencoded::Serializer::new(String::new()).append_pair("grant_type","client_credentials")
        .append_pair("client_id",&pair.client_id).append_pair("client_secret",&pair.client_secret).finish();
    let bytes = post(TOKEN_URL,body.as_bytes(),"Content-Type: application/x-www-form-urlencoded\r\nAccept: application/json")?;
    #[derive(Deserialize)]
    struct Response {access_token:String, token_type:String, expires_in:u64}
    let token: Response = serde_json::from_slice(&bytes).map_err(|_| "Twitch 令牌响应无效")?;
    if !safe_field(&token.access_token) || !token.token_type.eq_ignore_ascii_case("bearer") || token.expires_in == 0 {return Err("Twitch 令牌响应无效".into());}
    let expires = Instant::now().checked_add(Duration::from_secs(token.expires_in.saturating_sub(30))).ok_or("Twitch 有效期无效")?;
    *cache = Some(Token {revision:pair.revision.clone(),value:token.access_token.clone(),expires});
    Ok(token.access_token)
}

pub(super) fn games(query: &str, proxy: Proxy) -> Result<Value,String> {
    let mut cache = TOKEN.lock().map_err(|_| CREDENTIAL_ERROR)?;
    let pair = read(&entry("igdb")?)?.ok_or(NEEDS_KEYS)?;
    let mut post = |url: &str, body: &[u8], headers: &str| http::private_post(proxy,Url::parse(url).unwrap(),body,headers);
    request_games(&pair, &mut cache, query, &mut post)
}

fn request_games(pair: &Credentials, cache: &mut Option<Token>, query: &str, post: &mut impl FnMut(&str, &[u8], &str) -> Result<Vec<u8>,String>) -> Result<Value,String> {
    for attempt in 0..2 {
        let bearer = access_token(pair,cache,post)?;
        let headers = format!("Content-Type: text/plain\r\nAccept: application/json\r\nClient-ID: {}\r\nAuthorization: Bearer {bearer}",pair.client_id);
        match post(GAMES_URL,query.as_bytes(),&headers) {
            Err(error) if error == http::IGDB_UNAUTHORIZED => {
                *cache = None;
                if attempt == 1 {return Err(error);}
            }
            result => return serde_json::from_slice(&result?).map_err(|_| "IGDB 响应不是 JSON".into()),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plugin_vault_replaces_the_whole_pair_and_clears_idempotently() {
        assert!(entry("steam").is_err());
        assert!(entry("unknown").is_err());
        let vault = Entry::new("Afterglow.StorePlugin.Test", &uuid::Uuid::new_v4().to_string()).unwrap();
        assert!(read(&vault).unwrap().is_none());
        save(&vault,"fixtureA".into(),"secretA".into()).unwrap();
        let original = read(&vault).unwrap().unwrap();
        assert!(save(&vault,"invalid\r\n".into(),"secretB".into()).is_err());
        assert_eq!(read(&vault).unwrap().unwrap().revision,original.revision);
        save(&vault,"fixtureB".into(),"secretB".into()).unwrap();
        let next = read(&vault).unwrap().unwrap();
        assert_ne!(next.revision,original.revision);
        assert_eq!((next.client_id.as_str(),next.client_secret.as_str()),("fixtureB","secretB"));
        clear(&vault).unwrap();
        clear(&vault).unwrap();
        assert!(read(&vault).unwrap().is_none());
    }

    #[test]
    fn corrupt_vault_entry_can_be_replaced_or_cleared() {
        let vault = Entry::new("Afterglow.StorePlugin.Test", &uuid::Uuid::new_v4().to_string()).unwrap();
        vault.set_password("invalid JSON").unwrap();
        assert_eq!(credential_status(read(&vault)), Ok(CredentialStatus::Corrupt));
        save(&vault, "fixture".into(), "replacement".into()).unwrap();
        assert_eq!(credential_status(read(&vault)), Ok(CredentialStatus::Configured));
        vault.set_password("{}").unwrap();
        assert_eq!(credential_status(read(&vault)), Ok(CredentialStatus::Corrupt));
        clear(&vault).unwrap();
        assert_eq!(credential_status(read(&vault)), Ok(CredentialStatus::Missing));
        assert_eq!(credential_status(Err(ReadError::Unavailable)), Err(CREDENTIAL_ERROR.into()));
    }

    #[test]
    fn token_is_host_only_reused_and_renewed_on_expiry_rotation_or_401() {
        let mut pair = Credentials {client_id:"fixture".into(),client_secret:"sample+=&".into(),revision:"one".into()};
        let mut cache = None;
        let mut exchanges = 0;
        let mut queries = 0;
        let mut post = |url:&str, bytes:&[u8], headers:&str| {
            if url == TOKEN_URL {
                exchanges += 1;
                assert!(!headers.contains("Bearer"));
                assert_eq!(form_urlencoded::parse(bytes).find(|(key,_)| key == "client_secret").unwrap().1,"sample+=&");
                Ok(json!({"token_type":"bearer","access_token":format!("token{exchanges}"),"expires_in":120}).to_string().into_bytes())
            } else {
                assert_eq!(url,GAMES_URL);
                assert_eq!(bytes,b"fields name;");
                assert!(headers.contains(&format!("Client-ID: fixture\r\nAuthorization: Bearer token{exchanges}")));
                assert!(!headers.contains("sample"));
                queries += 1;
                if queries == 2 {Err(http::IGDB_UNAUTHORIZED.into())} else {Ok(b"[]".to_vec())}
            }
        };
        for _ in 0..3 {request_games(&pair,&mut cache,"fields name;",&mut post).unwrap();}
        cache.as_mut().unwrap().expires = Instant::now();
        request_games(&pair,&mut cache,"fields name;",&mut post).unwrap();
        pair.revision = "two".into();
        request_games(&pair,&mut cache,"fields name;",&mut post).unwrap();
        assert_eq!((exchanges,queries),(4,6));
    }
}
