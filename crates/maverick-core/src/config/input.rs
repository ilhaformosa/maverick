//! Shared YAML decoding, version dispatch and redacted unknown-key locations.
//! The client, server and policy readers still validate their own settings.
use std::fmt;

use serde::de::{Error as _, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;

use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ConfigVersion {
    V1,
    V2,
    Unsupported,
}

impl<'de> Deserialize<'de> for ConfigVersion {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(ConfigVersionValueVisitor)
    }
}

struct ConfigVersionDocument(ConfigVersion);

impl<'de> Deserialize<'de> for ConfigVersionDocument {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer
            .deserialize_map(ConfigVersionRootVisitor)
            .map(Self)
    }
}

struct ConfigVersionRootVisitor;

impl<'de> Visitor<'de> for ConfigVersionRootVisitor {
    type Value = ConfigVersion;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a configuration mapping")
    }

    fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut version = None;
        while let Some(key) = map.next_key::<ConfigVersionKey>()? {
            match key {
                ConfigVersionKey::Version => {
                    if version.is_some() {
                        return Err(A::Error::custom("invalid configuration version metadata"));
                    }
                    version = Some(map.next_value::<ConfigVersion>()?);
                }
                ConfigVersionKey::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }

        version.ok_or_else(|| A::Error::custom("invalid configuration version metadata"))
    }
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "snake_case")]
enum ConfigVersionKey {
    Version,
    #[serde(other)]
    Other,
}

struct ConfigVersionValueVisitor;

impl<'de> Visitor<'de> for ConfigVersionValueVisitor {
    type Value = ConfigVersion;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an integer configuration version")
    }

    fn visit_i64<E>(self, value: i64) -> std::result::Result<Self::Value, E> {
        Ok(match value {
            1 => ConfigVersion::V1,
            2 => ConfigVersion::V2,
            _ => ConfigVersion::Unsupported,
        })
    }

    fn visit_i128<E>(self, value: i128) -> std::result::Result<Self::Value, E> {
        Ok(match value {
            1 => ConfigVersion::V1,
            2 => ConfigVersion::V2,
            _ => ConfigVersion::Unsupported,
        })
    }

    fn visit_u64<E>(self, value: u64) -> std::result::Result<Self::Value, E> {
        Ok(match value {
            1 => ConfigVersion::V1,
            2 => ConfigVersion::V2,
            _ => ConfigVersion::Unsupported,
        })
    }

    fn visit_u128<E>(self, value: u128) -> std::result::Result<Self::Value, E> {
        Ok(match value {
            1 => ConfigVersion::V1,
            2 => ConfigVersion::V2,
            _ => ConfigVersion::Unsupported,
        })
    }
}

pub(super) enum ConfigVersionFailure {
    InvalidMetadata,
    /// A key other than `version` is repeated. The parser reports duplicates
    /// while reading, so the version probe sees them before the strict reader.
    DuplicateKey(serde_saphyr::Error),
}

pub(super) fn probe_config_version(
    input: &str,
) -> std::result::Result<ConfigVersion, ConfigVersionFailure> {
    with_yaml_deserializer(input, |deserializer| {
        ConfigVersionDocument::deserialize(deserializer)
    })
    .map(|document| document.0)
    .map_err(|error| match error {
        serde_saphyr::Error::DuplicateMappingKey { ref key, .. }
            if key.as_deref() != Some("version") =>
        {
            ConfigVersionFailure::DuplicateKey(error)
        }
        _ => ConfigVersionFailure::InvalidMetadata,
    })
}

fn config_version(input: &str) -> Result<ConfigVersion> {
    probe_config_version(input).map_err(|failure| match failure {
        ConfigVersionFailure::InvalidMetadata => {
            Error::Config("invalid configuration version metadata".into())
        }
        ConfigVersionFailure::DuplicateKey(error) => error.into(),
    })
}

/// Runs `f` against a YAML deserializer configured for every config reader.
///
/// Duplicate keys are errors, only `true`/`false` are booleans, `<<` is an
/// ordinary key (so the canonical readers reject it as unknown), `!!binary` is
/// not decoded into strings, and errors never quote source lines. CONFIG.md
/// lists the resulting rules.
pub(super) fn with_yaml_deserializer<'de, T, F>(
    input: &'de str,
    f: F,
) -> std::result::Result<T, serde_saphyr::Error>
where
    F: for<'e> FnOnce(
        serde_saphyr::Deserializer<'de, 'e>,
    ) -> std::result::Result<T, serde_saphyr::Error>,
{
    let options = serde_saphyr::options! {
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::Error,
        merge_keys: serde_saphyr::MergeKeyPolicy::AsOrdinary,
        strict_booleans: true,
        ignore_binary_tag_for_string: true,
        // The version probe skips other fields through IgnoredAny. Do not
        // reject string-shaped values before their declared type is read.
        reject_non_finite_typeless_float: false,
        with_snippet: false,
    };
    serde_saphyr::with_deserializer_from_str_with_options(input, options, f)
}

pub(super) fn from_versioned_yaml_str_rejecting_unknown_fields<'de, T>(input: &'de str) -> Result<T>
where
    T: Deserialize<'de>,
{
    match config_version(input)? {
        ConfigVersion::V1 => from_yaml_str_rejecting_unknown_fields(input),
        ConfigVersion::V2 | ConfigVersion::Unsupported => {
            Err(Error::Config("unsupported configuration version".into()))
        }
    }
}

fn from_yaml_str_rejecting_unknown_fields<'de, T>(input: &'de str) -> Result<T>
where
    T: Deserialize<'de>,
{
    let mut first_unknown_parent = None;
    let value = with_yaml_deserializer(input, |deserializer| {
        serde_ignored::deserialize(deserializer, |path| {
            if first_unknown_parent.is_none() {
                first_unknown_parent = Some(safe_unknown_parent_location(&path));
            }
        })
    })?;
    if let Some(location) = first_unknown_parent {
        return Err(Error::Config(format!(
            "unknown configuration key under {location}"
        )));
    }
    Ok(value)
}

pub(super) fn safe_unknown_parent_location(path: &serde_ignored::Path<'_>) -> String {
    const MAX_SEGMENTS: usize = 16;
    let mut location = String::new();
    let mut remaining_segments = MAX_SEGMENTS;

    if let serde_ignored::Path::Map { parent, .. } = path {
        append_safe_config_location(parent, &mut location, &mut remaining_segments);
    }
    if location.is_empty() {
        "<root>".into()
    } else {
        location
    }
}

fn append_safe_config_location(
    path: &serde_ignored::Path<'_>,
    location: &mut String,
    remaining_segments: &mut usize,
) -> bool {
    use serde_ignored::Path;

    let segment = match path {
        Path::Root => return true,
        Path::Map { parent, key } => {
            if !append_safe_config_location(parent, location, remaining_segments) {
                return false;
            }
            key.as_str()
        }
        Path::Seq { parent, index } => {
            if !append_safe_config_location(parent, location, remaining_segments) {
                return false;
            }
            return append_safe_config_segment(location, &index.to_string(), remaining_segments);
        }
        Path::Some { parent }
        | Path::NewtypeStruct { parent }
        | Path::NewtypeVariant { parent } => {
            return append_safe_config_location(parent, location, remaining_segments);
        }
    };
    append_safe_config_segment(location, segment, remaining_segments)
}

fn append_safe_config_segment(
    location: &mut String,
    segment: &str,
    remaining_segments: &mut usize,
) -> bool {
    const MAX_SEGMENT_LEN: usize = 48;
    const MAX_LOCATION_LEN: usize = 160;
    const INVALID_SEGMENT: &str = "<segment>";
    const TRUNCATED_LOCATION: &str = "<truncated>";

    if *remaining_segments == 0 {
        location.clear();
        location.push_str(TRUNCATED_LOCATION);
        return false;
    }
    *remaining_segments -= 1;

    let safe_segment = if !segment.is_empty()
        && segment.len() <= MAX_SEGMENT_LEN
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        segment
    } else {
        INVALID_SEGMENT
    };
    let separator_len = usize::from(!location.is_empty());
    if location.len() + separator_len + safe_segment.len() > MAX_LOCATION_LEN {
        location.clear();
        location.push_str(TRUNCATED_LOCATION);
        return false;
    }
    if separator_len == 1 {
        location.push('.');
    }
    location.push_str(safe_segment);
    true
}
