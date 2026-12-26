use serde::Serialize;
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SecretStatus {
    Missing,
    Configured,
    Corrupt,
}

#[derive(Debug, PartialEq)]
pub(crate) enum SecretError {
    InvalidKey,
    Corrupt,
    Unavailable,
}

static LOCK: Mutex<()> = Mutex::new(());

fn valid_key(key: &str) -> bool {
    key.starts_with("wrk-")
        && (5..=1024).contains(&key.len())
        && key.bytes().all(|byte| byte.is_ascii_graphic())
}

pub(crate) fn read_weread_key() -> Result<Option<(String, String)>, SecretError> {
    let _guard = LOCK.lock().map_err(|_| SecretError::Unavailable)?;
    let Some(record) = backend::read()? else {
        return Ok(None);
    };
    let (revision, key) = record.split_once('\n').ok_or(SecretError::Corrupt)?;
    if !valid_key(key) || Uuid::parse_str(revision).is_err() {
        return Err(SecretError::Corrupt);
    }
    Ok(Some((key.to_owned(), revision.to_owned())))
}

pub(crate) fn save_weread_key(api_key: &str) -> Result<SecretStatus, SecretError> {
    if !valid_key(api_key) {
        return Err(SecretError::InvalidKey);
    }
    let _guard = LOCK.lock().map_err(|_| SecretError::Unavailable)?;
    // 可见 ASCII 不含换行，固定长度的版本标识与 Key 一次写入同一凭据。
    backend::save(&format!("{}\n{api_key}", Uuid::new_v4()))?;
    Ok(SecretStatus::Configured)
}

pub(crate) fn clear_weread_key() -> Result<SecretStatus, SecretError> {
    let _guard = LOCK.lock().map_err(|_| SecretError::Unavailable)?;
    backend::clear()?;
    Ok(SecretStatus::Missing)
}

pub(crate) fn weread_key_status() -> Result<SecretStatus, SecretError> {
    match read_weread_key() {
        Ok(None) => Ok(SecretStatus::Missing),
        Ok(Some(_)) => Ok(SecretStatus::Configured),
        Err(SecretError::Corrupt) => Ok(SecretStatus::Corrupt),
        Err(error) => Err(error),
    }
}

#[cfg(all(windows, not(test)))]
mod backend {
    use super::SecretError;
    use keyring::{Entry, Error};

    fn entry() -> Result<Entry, SecretError> {
        Entry::new("Afterglow.WeRead", "skill").map_err(|_| SecretError::Unavailable)
    }

    pub(super) fn read() -> Result<Option<String>, SecretError> {
        match entry()?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(Error::NoEntry) => Ok(None),
            Err(Error::BadEncoding(_)) => Err(SecretError::Corrupt),
            Err(_) => Err(SecretError::Unavailable),
        }
    }

    pub(super) fn save(value: &str) -> Result<(), SecretError> {
        entry()?
            .set_password(value)
            .map_err(|_| SecretError::Unavailable)
    }

    pub(super) fn clear() -> Result<(), SecretError> {
        match entry()?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(_) => Err(SecretError::Unavailable),
        }
    }
}

#[cfg(all(target_os = "android", not(test)))]
mod backend {
    use super::SecretError;
    use crate::android_bridge;
    use tauri::tao::platform::android::prelude::JString;

    const NAME: &str = "weread";

    pub(super) fn read() -> Result<Option<String>, SecretError> {
        android_bridge(|env, bridge| {
            let name = env.new_string(NAME)?;
            let value = env
                .call_method(
                    bridge,
                    "readSecret",
                    "(Ljava/lang/String;)Ljava/lang/String;",
                    &[(&name).into()],
                )?
                .l()?;
            if value.is_null() {
                return Ok(None);
            }
            Ok(Some(env.get_string(&JString::from(value))?.into()))
        })
        .map_err(|_| SecretError::Unavailable)
    }

    pub(super) fn save(value: &str) -> Result<(), SecretError> {
        android_bridge(|env, bridge| {
            let name = env.new_string(NAME)?;
            let value = env.new_string(value)?;
            env.call_method(
                bridge,
                "saveSecret",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[(&name).into(), (&value).into()],
            )?;
            Ok(())
        })
        .map_err(|_| SecretError::Unavailable)
    }

    pub(super) fn clear() -> Result<(), SecretError> {
        android_bridge(|env, bridge| {
            let name = env.new_string(NAME)?;
            env.call_method(
                bridge,
                "clearSecret",
                "(Ljava/lang/String;)V",
                &[(&name).into()],
            )?;
            Ok(())
        })
        .map_err(|_| SecretError::Unavailable)
    }
}

#[cfg(test)]
mod backend {
    use super::SecretError;
    use std::cell::RefCell;

    thread_local! {
        pub(super) static ENTRY: RefCell<Result<Option<String>, SecretError>> = const { RefCell::new(Ok(None)) };
    }

    pub(super) fn read() -> Result<Option<String>, SecretError> {
        ENTRY.with_borrow(|entry| {
            entry
                .as_ref()
                .cloned()
                .map_err(|_| SecretError::Unavailable)
        })
    }

    pub(super) fn save(value: &str) -> Result<(), SecretError> {
        ENTRY.set(Ok(Some(value.to_owned())));
        Ok(())
    }

    pub(super) fn clear() -> Result<(), SecretError> {
        ENTRY.set(Ok(None));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_rotate_atomically_and_delete_idempotently() {
        assert_eq!(weread_key_status(), Ok(SecretStatus::Missing));
        let key = format!("wrk-{}", "x".repeat(1020));
        assert_eq!(save_weread_key(&key), Ok(SecretStatus::Configured));
        let (saved, revision) = read_weread_key().unwrap().unwrap();
        assert!(saved == key);
        for invalid in [
            "",
            "wrk-",
            "key-x",
            "wrk-x y",
            "wrk-书",
            "wrk-a\n",
            "wrk-\x7f",
            &format!("{key}x"),
        ] {
            assert_eq!(save_weread_key(invalid), Err(SecretError::InvalidKey));
        }
        assert!(read_weread_key().unwrap().unwrap().1 == revision);
        save_weread_key(&key).unwrap();
        assert!(read_weread_key().unwrap().unwrap().1 != revision);
        assert_eq!(weread_key_status(), Ok(SecretStatus::Configured));
        for _ in 0..2 {
            assert_eq!(clear_weread_key(), Ok(SecretStatus::Missing));
            assert!(read_weread_key().unwrap().is_none());
        }
    }

    #[test]
    fn corrupt_records_can_be_replaced_and_access_errors_are_distinct() {
        for invalid in ["", "bad\nwrk-x", &format!("{}\nwrk-", Uuid::new_v4())] {
            backend::save(invalid).unwrap();
            assert!(matches!(read_weread_key(), Err(SecretError::Corrupt)));
            assert_eq!(weread_key_status(), Ok(SecretStatus::Corrupt));
        }
        save_weread_key("wrk-example").unwrap();
        assert_eq!(
            serde_json::to_value(weread_key_status().unwrap()).unwrap(),
            "configured"
        );
        backend::ENTRY.set(Err(SecretError::Unavailable));
        assert_eq!(weread_key_status(), Err(SecretError::Unavailable));
    }
}
