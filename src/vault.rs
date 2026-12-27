//! Logins, and where they are kept. On disk they are encrypted by Windows and
//! can only be read by the same Windows user on the same PC.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Login {
    /// Tells logins apart. Stays the same when the tokens are renewed.
    pub user: String,
    pub token: String,
    pub refresh: String,
}

// Keeps tokens out of any debug output.
impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Login(hidden)")
    }
}

struct Claims {
    user: Option<String>,
    expires: f64,
}

fn claims(token: &str) -> Option<Claims> {
    let body = decode_base64url(token.split('.').nth(1)?)?;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let user = v.get("sub").map(|s| s.as_str().map_or_else(|| s.to_string(), str::to_owned));
    Some(Claims { user, expires: v.get("exp")?.as_f64()? })
}

fn decode_base64url(s: &str) -> Option<Vec<u8>> {
    let (mut bits, mut n, mut out) = (0u32, 0, Vec::new());
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

/// The first token written after `label`, as in `"token": "abc"`.
fn labelled(text: &str, label: &str) -> Option<String> {
    let quoted = |q: char| text.find(&format!("{q}{label}{q}")).map(|i| i + label.len() + 2);
    let rest = &text[quoted('"').or_else(|| quoted('\''))?..];
    words(rest).next().map(str::to_owned)
}

/// Anything long and random enough to be a token.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))
        .filter(|w| w.len() >= 32 && w.bytes().any(|b| b.is_ascii_digit()))
}

impl Login {
    /// Finds the login in whatever was pasted: both tokens, or only the
    /// long-lived one, with any other text around them.
    pub fn from_paste(text: &str, now: f64) -> Result<Self, &'static str> {
        let mut signed: Vec<(&str, Claims)> = words(text).filter_map(|w| Some((w, claims(w)?))).collect();
        signed.sort_by(|a, b| a.1.expires.total_cmp(&b.1.expires));
        signed.dedup_by(|a, b| a.0 == b.0);
        if let Some((longest, last)) = signed.last() {
            if signed.iter().any(|s| s.1.user != last.user) {
                return Err("That contains two different logins. Add them one at a time.");
            }
            if last.expires <= now {
                return Err("That login has expired. Sign in to gumtune again and copy a new one.");
            }
            let token = if signed.len() > 1 { signed[0].0 } else { "" };
            return Ok(Self::new(token, longest));
        }
        // Tokens that say nothing about themselves: go by label, then by order.
        if let Some(refresh) = labelled(text, "refresh_token") {
            return Ok(Self::new(&labelled(text, "token").unwrap_or_default(), &refresh));
        }
        match words(text).collect::<Vec<_>>()[..] {
            [refresh] => Ok(Self::new("", refresh)),
            [token, refresh] => Ok(Self::new(token, refresh)),
            _ => Err("That doesn't contain a gumtune login. Copy it again and paste all of it."),
        }
    }

    fn new(token: &str, refresh: &str) -> Self {
        let user = claims(refresh).and_then(|c| c.user).unwrap_or_else(|| {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut h = DefaultHasher::new();
            refresh.hash(&mut h);
            format!("{:x}", h.finish())
        });
        Self { user, token: token.into(), refresh: refresh.into() }
    }

    /// True when the short-lived token needs renewing first.
    pub fn stale(&self, now: f64) -> bool {
        self.token.is_empty() || claims(&self.token).is_some_and(|c| c.expires < now + 60.0)
    }
}

pub fn folder() -> PathBuf {
    #[cfg(feature = "shots")]
    if let Some(dir) = std::env::var_os("ATLAS_DATA") {
        return dir.into();
    }
    eframe::storage_dir(crate::NAME).unwrap_or_else(std::env::temp_dir)
}

/// Writes next to the old file first, so a crash cannot leave half a file.
pub fn write(name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let path = folder().join(name);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("new");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(temp, path)
}

const FILE: &str = "logins.dat";

pub fn load() -> Vec<Login> {
    let read = || serde_json::from_slice(&protect(&std::fs::read(folder().join(FILE)).ok()?, false)?).ok();
    read().unwrap_or_default()
}

pub fn save(logins: &[Login]) -> bool {
    if logins.is_empty() {
        let gone = std::fs::remove_file(folder().join(FILE));
        return gone.is_ok() || gone.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    }
    serde_json::to_vec(logins)
        .ok()
        .and_then(|plain| protect(&plain, true))
        .is_some_and(|secret| write(FILE, &secret).is_ok())
}

/// Encrypts or decrypts with the key Windows holds for this user.
#[cfg(windows)]
fn protect(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
    };
    let input = CRYPT_INTEGER_BLOB { cbData: data.len().try_into().ok()?, pbData: data.as_ptr().cast_mut() };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: `input` points at `data` for the whole call and is only read.
    // On success `out` is a buffer Windows allocated, copied before it is freed.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Some(bytes)
    }
}

/// There is no safe place to keep logins elsewhere, so they are not saved.
#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A made-up token with the same shape as a real one.
    pub fn fake(user: &str, expires: u64) -> String {
        const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let encode = |s: &str| {
            let (mut out, mut bits, mut n) = (String::new(), 0u32, 0);
            for b in s.bytes() {
                bits = bits << 8 | b as u32;
                n += 8;
                while n >= 6 {
                    n -= 6;
                    out.push(SET[(bits >> n & 63) as usize] as char);
                }
            }
            if n > 0 {
                out.push(SET[(bits << (6 - n) & 63) as usize] as char);
            }
            out
        };
        let body = format!(r#"{{"sub":"{user}","exp":{expires}}}"#);
        format!("{}.{}.c2ln", encode(r#"{"alg":"HS256"}"#), encode(&body))
    }

    #[test]
    fn finds_tokens_in_any_paste() {
        let (short, long) = (fake("7", 2_000), fake("7", 90_000));
        let paste = format!(r#"localStorage.setItem("refresh_token", "{long}"); localStorage.setItem("token", "{short}");"#);
        for text in [paste, format!("{short} {long}")] {
            let l = Login::from_paste(&text, 1_000.0).unwrap();
            assert_eq!((&l.token, &l.refresh), (&short, &long));
            assert_eq!(l.user, "7");
            assert!(!l.stale(1_000.0) && l.stale(1_990.0));
        }
        let only = Login::from_paste(&long, 1_000.0).unwrap();
        assert!(only.stale(1_000.0) && only.refresh == long);
    }

    #[test]
    fn accepts_tokens_that_carry_no_details() {
        let (a, b) = ("a1".repeat(20), "b2".repeat(20));
        let avatar = "c3".repeat(16);
        let snippet = format!(r#"setItem("user", "{avatar}"); setItem("refresh_token", "{b}"); setItem("token", "{a}")"#);
        for text in [snippet, format!("{a} {b}")] {
            let l = Login::from_paste(&text, 0.0).unwrap();
            assert_eq!((&l.token, &l.refresh), (&a, &b));
            assert!(!l.stale(1e12) && !l.user.is_empty());
        }
    }

    #[test]
    fn rejects_bad_pastes() {
        assert!(Login::from_paste("hello", 0.0).is_err());
        assert!(Login::from_paste("eyJ.a.b", 0.0).is_err());
        assert!(Login::from_paste(&fake("7", 10), 1_000.0).is_err());
        assert!(Login::from_paste(&format!("{} {}", fake("7", 5_000), fake("8", 9_000)), 0.0).is_err());
    }

    #[test]
    #[cfg(windows)]
    fn encryption_round_trips_and_hides_the_text() {
        let secret = protect(b"my login", true).unwrap();
        assert!(!secret.windows(8).any(|w| w == b"my login"));
        assert_eq!(protect(&secret, false).unwrap(), b"my login");
        assert!(protect(b"garbage", false).is_none());
    }

    #[test]
    fn debug_output_never_shows_tokens() {
        let l = Login { user: String::new(), token: "secret".into(), refresh: "secret".into() };
        assert!(!format!("{l:?}").contains("secret"));
    }
}
