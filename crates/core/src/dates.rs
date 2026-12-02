use anyhow::Result;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

use crate::model::content::FrontMatter;

pub(crate) fn validate_frontmatter_dates(frontmatter: &FrontMatter, source: &str) -> Result<()> {
    validate_date_field("published_at", frontmatter.published_at.as_deref(), source)?;
    validate_date_field("updated_at", frontmatter.updated_at.as_deref(), source)?;
    validate_date_field("expires_at", frontmatter.expires_at.as_deref(), source)?;
    Ok(())
}

fn validate_date_field(field: &str, value: Option<&str>, source: &str) -> Result<()> {
    let Some(value) = value else {
        return Ok(());
    };
    if timestamp(value).is_some() {
        Ok(())
    } else {
        anyhow::bail!(
            "Invalid frontmatter date `{}` in {}: `{}`. Expected YYYY-MM-DD or RFC3339.",
            field,
            source,
            value
        )
    }
}

/// Date-only frontmatter becomes effective at midnight UTC. Timestamps keep
/// the instant specified by their offset, including fractional seconds.
pub(crate) fn timestamp(value: &str) -> Option<OffsetDateTime> {
    if value.len() == 10 {
        OffsetDateTime::parse(&format!("{value}T00:00:00Z"), &Rfc3339).ok()
    } else {
        OffsetDateTime::parse(value, &Rfc3339).ok()
    }
}

pub(crate) fn feed_timestamp(value: &str) -> Option<String> {
    timestamp(value)?
        .to_offset(UtcOffset::UTC)
        .format(&Rfc3339)
        .ok()
}

#[cfg(test)]
mod tests {
    use super::timestamp;

    #[test]
    fn accepts_calendar_dates_and_rfc3339() {
        assert!(timestamp("2026-07-07").is_some());
        assert!(timestamp("2024-02-29").is_some());
        assert!(timestamp("2026-07-07T12:34:56Z").is_some());
        assert!(timestamp("2026-07-07T12:34:56.789+08:00").is_some());
    }

    #[test]
    fn rejects_invalid_dates() {
        assert!(timestamp("2026-02-29").is_none());
        assert!(timestamp("2026-13-01").is_none());
        assert!(timestamp("2026-07-07 12:34:56").is_none());
        assert!(timestamp("2026-07-07T25:34:56Z").is_none());
    }

    #[test]
    fn feed_dates_are_serialized_once_at_the_correct_instant() {
        assert_eq!(
            super::feed_timestamp("2024-02-12").as_deref(),
            Some("2024-02-12T00:00:00Z")
        );
        assert_eq!(
            super::feed_timestamp("2024-02-12T00:15:30.123+08:00").as_deref(),
            Some("2024-02-11T16:15:30.123Z")
        );
    }
}
