//! One shared password, and session cookies kept in memory.

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use rand::RngCore;
use std::sync::PoisonError;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

pub const COOKIE: &str = "pi_dante_session";
pub const MIN_PASSWORD: usize = 8;
const SESSION: Duration = Duration::from_secs(12 * 3600);
const MAX_SESSIONS: usize = 100;
const MAX_FAILURES: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(60);

pub fn hash(password: &str) -> Result<String, String> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(format!("the password needs at least {MIN_PASSWORD} characters"));
    }
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub enum Login {
    Ok(String),
    Wrong,
    /// No password has been set on the device.
    Disabled,
    Locked,
}

pub struct Auth {
    file: PathBuf,
    sessions: Mutex<HashMap<String, Instant>>,
    failures: Mutex<(u32, Option<Instant>)>,
}

impl Auth {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self {
            file: file.into(),
            sessions: Mutex::default(),
            failures: Mutex::default(),
        }
    }

    fn stored(&self) -> Option<String> {
        let s = std::fs::read_to_string(&self.file).ok()?;
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_owned())
    }

    pub fn password_set(&self) -> bool {
        self.stored().is_some()
    }

    /// Slow on purpose; call it outside the async threads.
    pub fn login(&self, password: &str) -> Login {
        let Some(stored) = self.stored() else { return Login::Disabled };
        // Held while hashing, so guesses cannot run in parallel.
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(until) = failures.1 {
            if Instant::now() < until {
                return Login::Locked;
            }
            *failures = (0, None);
        }
        let ok = PasswordHash::new(&stored).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok());
        if !ok {
            failures.0 += 1;
            if failures.0 >= MAX_FAILURES {
                failures.1 = Some(Instant::now() + LOCKOUT);
            }
            return Login::Wrong;
        }
        *failures = (0, None);
        let mut bytes = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.retain(|_, t| t.elapsed() < SESSION);
        if sessions.len() >= MAX_SESSIONS {
            sessions.clear();
        }
        sessions.insert(token.clone(), Instant::now());
        Login::Ok(token)
    }

    pub fn valid(&self, token: &str) -> bool {
        self.password_set()
            && self
                .sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(token)
                .is_some_and(|t| t.elapsed() < SESSION)
    }

    pub fn logout(&self, token: &str) {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner).remove(token);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(name: &str, password: Option<&str>) -> Auth {
        let f = std::env::temp_dir().join(format!("pi-dante-auth-{name}-{}", std::process::id()));
        match password {
            Some(p) => std::fs::write(&f, hash(p).unwrap()).unwrap(),
            None => drop(std::fs::remove_file(&f)),
        }
        Auth::new(f)
    }

    #[test]
    fn login_and_logout() {
        let a = auth("ok", Some("correct horse"));
        let Login::Ok(t) = a.login("correct horse") else { panic!() };
        assert!(a.valid(&t) && !a.valid("") && !a.valid("x"));
        a.logout(&t);
        assert!(!a.valid(&t));
    }

    #[test]
    fn no_password_means_no_login() {
        let a = auth("none", None);
        assert!(matches!(a.login(""), Login::Disabled));
    }

    #[test]
    fn locks_after_failures() {
        let a = auth("lock", Some("correct horse"));
        for _ in 0..MAX_FAILURES {
            assert!(matches!(a.login("wrong"), Login::Wrong));
        }
        assert!(matches!(a.login("correct horse"), Login::Locked));
    }

    #[test]
    fn short_passwords_are_rejected() {
        assert!(hash("short").is_err());
    }
}
