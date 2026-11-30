//! The Rust release policy the Vesper port replaced (frozen for the compiler seed).
use crate::engine::check::compare;
use crate::*;
use semver::Version;
use std::cmp::Ordering;

fn version(text: &str, side: ReleaseVersionSide) -> Result<Version, ReleaseVersionError> {
    Version::parse(text).map_err(|error| ReleaseVersionError {
        side,
        version: text.into(),
        message: error.to_string(),
    })
}

pub(crate) fn check_release(
    old: &Interface,
    new: &Interface,
    old_version: &str,
    new_version: &str,
) -> Result<ReleaseReport, ReleaseVersionError> {
    let before = version(old_version, ReleaseVersionSide::Old)?;
    let after = version(new_version, ReleaseVersionSide::New)?;
    let comparison = compare(old, new);
    let required_bump = comparison.classification;
    let required = match required_bump {
        Classification::Patch => Some(ReleaseBump::Patch),
        Classification::Minor => Some(ReleaseBump::Minor),
        Classification::Major => Some(ReleaseBump::Major),
        Classification::Unknown => None,
    };
    let actual_bump = if after.major > before.major {
        Some(ReleaseBump::Major)
    } else if after.major == before.major && after.minor > before.minor {
        Some(ReleaseBump::Minor)
    } else if after.major == before.major
        && after.minor == before.minor
        && after.patch > before.patch
    {
        Some(ReleaseBump::Patch)
    } else {
        None
    };
    let mut issues = vec![];
    if required.is_none() {
        issues.push(ReleaseIssue {
            code: ReleaseIssueCode::UnknownInterface,
            message: "unsupported or unknown interface contracts cannot certify a release".into(),
        });
    }
    if !before.pre.is_empty() || !after.pre.is_empty() {
        issues.push(ReleaseIssue {
            code: ReleaseIssueCode::PrereleaseUnsupported,
            message: "release policy 1 does not classify prerelease version transitions".into(),
        });
    }
    if after.cmp_precedence(&before) != Ordering::Greater {
        issues.push(ReleaseIssue {
            code: ReleaseIssueCode::NonIncreasingVersion,
            message: "candidate precedence must increase; build metadata is ignored".into(),
        });
    }
    if let (Some(actual), Some(required)) = (actual_bump, required)
        && actual < required
    {
        issues.push(ReleaseIssue {
            code: ReleaseIssueCode::InsufficientBump,
            message: format!(
                "interface change requires a {required} bump; candidate has a {actual} bump"
            ),
        });
    }
    Ok(ReleaseReport {
        policy_version: RELEASE_POLICY_VERSION,
        old_version: before.to_string(),
        new_version: after.to_string(),
        comparison,
        required_bump,
        actual_bump,
        accepted: issues.is_empty(),
        issues,
    })
}
