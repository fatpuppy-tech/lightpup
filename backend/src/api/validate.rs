//! Input validation shared by the handlers.

use crate::{AppResult, Error};

pub const NAME_MAX_LEN: usize = 256;
const DOMAIN_MAX_LEN: usize = 253;

pub fn invalid<T>(message: impl Into<String>) -> AppResult<T> {
    Err(Error::InvalidInput(message.into()))
}

/// Trim a required name and check its length.
pub fn valid_name(name: &str, max_len: usize) -> AppResult<&str> {
    let name = name.trim();
    if name.is_empty() {
        return invalid("Name is required");
    }
    if name.len() > max_len {
        return invalid(format!("Name must be at most {max_len} characters"));
    }
    Ok(name)
}

pub fn valid_username(name: &str) -> AppResult<&str> {
    match name.trim() {
        name if (1..=64).contains(&name.len()) => Ok(name),
        _ => invalid("Username must be 1–64 characters"),
    }
}

pub fn validate_password(password: &str) -> AppResult<()> {
    if password.len() < 8 {
        return invalid("Password must be at least 8 characters");
    }
    Ok(())
}

/// Environment variable name. Rejects what would silently set a different variable.
pub fn valid_env_key(key: &str) -> AppResult<&str> {
    let key = key.trim();
    if key.is_empty() || key.contains(['=', '\0']) || key.contains(char::is_whitespace) {
        return invalid("Variable names cannot be empty or contain spaces or \"=\"");
    }
    Ok(key)
}

/// Trim and lowercase a hostname. Also used to build certificate paths, so it must never allow `/`
/// or `..`.
pub fn valid_domain(domain: &str) -> AppResult<String> {
    let domain = domain.trim();
    let valid_label = |label: &str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    if domain.len() > DOMAIN_MAX_LEN || !domain.split('.').all(valid_label) {
        return invalid(format!("\"{domain}\" is not a valid domain"));
    }
    Ok(domain.to_ascii_lowercase())
}

/// Trim, and treat an empty string as "not set".
pub fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_validation() {
        for ok in ["localhost", "app.example.com", "a-b.example.com"] {
            assert_eq!(valid_domain(ok).unwrap(), ok);
        }
        assert_eq!(
            valid_domain(" App.Example.com ").unwrap(),
            "app.example.com"
        );
        for bad in [
            "", ".", "..", "../etc", "a/b", "-a.com", "a..com", "a b.com",
        ] {
            assert!(valid_domain(bad).is_err(), "{bad}");
        }
    }
}
