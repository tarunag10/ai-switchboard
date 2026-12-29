use super::*;

pub(super) fn canonical_sha256<T: Serialize>(value: &T) -> Result<String, RouterShadowStoreError> {
    let canonical = serde_json::to_vec(value).map_err(json_error)?;
    Ok(format!("sha256:{:x}", Sha256::digest(canonical)))
}

pub(super) fn json_error(error: serde_json::Error) -> RouterShadowStoreError {
    RouterShadowStoreError::Validation(format!("canonical JSON: {error}"))
}

pub(super) fn parse_json<T: for<'de> Deserialize<'de>>(
    value: &str,
    label: &str,
) -> Result<T, RouterShadowStoreError> {
    serde_json::from_str(value)
        .map_err(|error| RouterShadowStoreError::Corrupt(format!("{label}: {error}")))
}

pub(super) fn canonical_timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(super) fn require_canonical_timestamp(
    value: &str,
    label: &str,
) -> Result<(), RouterShadowStoreError> {
    let parsed = parse_timestamp(value, label)?;
    if canonical_timestamp(parsed) != value {
        return Err(RouterShadowStoreError::Validation(format!(
            "{label} is not canonical RFC3339 UTC"
        )));
    }
    Ok(())
}

pub(super) fn parse_timestamp(
    value: &str,
    label: &str,
) -> Result<DateTime<Utc>, RouterShadowStoreError> {
    DateTime::parse_from_rfc3339(value)
        .map(|timestamp| timestamp.with_timezone(&Utc))
        .map_err(|_| RouterShadowStoreError::Validation(format!("{label} is not RFC3339")))
}

pub(super) fn validate_prefixed_uuid(
    value: &str,
    prefix: &str,
    label: &str,
) -> Result<(), RouterShadowStoreError> {
    let suffix = value.strip_prefix(prefix).ok_or_else(|| {
        RouterShadowStoreError::Validation(format!("{label} has the wrong native prefix"))
    })?;
    let parsed = Uuid::parse_str(suffix)
        .map_err(|_| RouterShadowStoreError::Validation(format!("{label} is not a UUID")))?;
    if parsed.to_string() != suffix {
        return Err(RouterShadowStoreError::Validation(format!(
            "{label} is not canonical"
        )));
    }
    Ok(())
}

pub(super) fn validate_digest(value: &str, label: &str) -> Result<(), RouterShadowStoreError> {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return Err(RouterShadowStoreError::Validation(format!(
            "{label} must use sha256"
        )));
    };
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(RouterShadowStoreError::Validation(format!(
            "{label} is malformed"
        )));
    }
    Ok(())
}

pub(super) fn to_bool(value: i64, label: &str) -> Result<bool, RouterShadowStoreError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(RouterShadowStoreError::Corrupt(format!(
            "{label} is not boolean"
        ))),
    }
}

pub(super) fn to_u64(value: i64, label: &str) -> Result<u64, RouterShadowStoreError> {
    u64::try_from(value)
        .map_err(|_| RouterShadowStoreError::Corrupt(format!("{label} is negative")))
}

pub(super) fn to_u32(value: i64, label: &str) -> Result<u32, RouterShadowStoreError> {
    u32::try_from(value)
        .map_err(|_| RouterShadowStoreError::Corrupt(format!("{label} is outside range")))
}

pub(super) fn to_u16(value: i64, label: &str) -> Result<u16, RouterShadowStoreError> {
    u16::try_from(value)
        .map_err(|_| RouterShadowStoreError::Corrupt(format!("{label} is outside range")))
}
