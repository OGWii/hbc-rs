//! Resolve the app's IOS request while HBC can still show a refusal.
//! No launch path changes IOS permissions or edits the child metadata.

use super::IosLaunchPolicy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IosState {
    pub(super) version: i32,
    pub(super) revision: i32,
    pub(super) granted: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum IosAction {
    Keep,
    Reload(i32),
    Authorized(IosState),
}

/// A checked, single-use transition, not a request to obtain new access.
#[derive(Debug)]
pub struct PreparedIosLaunch(pub(super) IosAction);

impl PreparedIosLaunch {
    pub(super) fn still_authorized(&self, current: IosState) -> bool {
        matches!(self.0, IosAction::Authorized(before) if current.granted && before == current)
    }
}

// None means the SDK found no supported installed title, not a lookup error.
fn resolve(
    policy: IosLaunchPolicy,
    preferred: Option<i32>,
    current: IosState,
) -> Result<PreparedIosLaunch, &'static str> {
    // This is the SDK's preferred-title range, not the range of all IOS slots.
    if policy.reload && preferred.is_some_and(|ios| !(28..=61).contains(&ios)) {
        return Err("Could not determine the preferred IOS. App not started.");
    }
    if !policy.ahb_access {
        if !policy.reload || policy.may_keep_current_ios(preferred.is_none(), current.version) {
            return Ok(PreparedIosLaunch(IosAction::Keep));
        }
        let ios = preferred.ok_or("No usable IOS was found. App not started.")?;
        return Ok(PreparedIosLaunch(IosAction::Reload(ios)));
    }
    if !current.granted {
        return Err("This app needs AHB hardware access. IOS has not granted it to HBC.");
    }
    if !(3..=255).contains(&current.version) || !(1..=65535).contains(&current.revision) {
        return Err("Could not verify the active IOS version. App not started.");
    }
    // An AHB request is not an explicit request for a different IOS. When
    // the SDK reports no installed preferred title, only its default IOS58
    // can satisfy that preference. Never substitute a different active IOS.
    if policy.reload && current.version != preferred.unwrap_or(58) {
        return Err("This app needs AHB access on a different IOS. App not started.");
    }
    Ok(PreparedIosLaunch(IosAction::Authorized(current)))
}

#[cfg(target_arch = "powerpc")]
pub(super) fn active_ios(check_access: bool) -> IosState {
    IosState {
        version: ogc_ios::get_version(),
        revision: ogc_ios::get_revision(),
        granted: check_access && ogc_system::has_ahbprot(),
    }
}

/// Check the current title's existing grant and the requested IOS before
/// settings, storage, network, video or controller teardown.
#[cfg(target_arch = "powerpc")]
pub fn prepare_ios_launch(policy: IosLaunchPolicy) -> Result<PreparedIosLaunch, &'static str> {
    let preferred = policy
        .reload
        .then(ogc_ios::get_preferred_version)
        .filter(|&version| version != ogc_ios::IOS_EBADVERSION);
    let current = active_ios(policy.ahb_access);
    let plan = resolve(policy, preferred, current);
    ogc_system::report(format_args!(
        "HBC: IOS preflight active={} rev={} preferred={preferred:?} request={policy:?} result={plan:?}\n",
        current.version, current.revision,
    ));
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::{app_ios_launch_policy, ios_launch_policy};
    use crate::metadata::parse_app_xml;

    const ACTIVE: IosState = IosState {
        version: 58,
        revision: 6176,
        granted: true,
    };

    #[test]
    fn authorized_current_ios_serves_an_ahb_request_without_changing_access() {
        let xml =
            parse_app_xml("<app><name>YAWM ModMii Edition</name><ahb_access/></app>").unwrap();
        let request = app_ios_launch_policy(Some(&xml));
        assert!(request.reload && request.ahb_access);
        for preferred in [Some(58), None] {
            let PreparedIosLaunch(action) = resolve(request, preferred, ACTIVE).unwrap();
            assert_eq!(action, IosAction::Authorized(ACTIVE));
        }
    }

    #[test]
    fn denied_access_stops_before_handoff_even_with_no_reload() {
        let denied = IosState {
            granted: false,
            ..ACTIVE
        };
        for reload in [true, false] {
            let request = IosLaunchPolicy {
                reload,
                ahb_access: true,
            };
            for preferred in [Some(58), None] {
                let message = resolve(request, preferred, denied).unwrap_err();
                assert!(
                    message.contains("AHB") && message.contains("not granted"),
                    "{message}"
                );
            }
        }
    }

    #[test]
    fn authorized_current_ios_must_match_the_requested_transition() {
        let request = ios_launch_policy(true);
        let other = IosState {
            version: 57,
            ..ACTIVE
        };
        assert!(
            resolve(request, Some(58), other)
                .unwrap_err()
                .contains("different IOS")
        );
        assert!(resolve(request, None, other).is_err());
        for invalid in [0, -1, 2, 256] {
            assert!(
                resolve(
                    request,
                    None,
                    IosState {
                        version: invalid,
                        ..ACTIVE
                    }
                )
                .is_err()
            );
        }
        for invalid in [0, -1, 65536] {
            assert!(
                resolve(
                    request,
                    Some(58),
                    IosState {
                        revision: invalid,
                        ..ACTIVE
                    }
                )
                .is_err()
            );
        }
    }

    #[test]
    fn lookup_errors_are_not_a_missing_title_or_a_valid_reload_target() {
        for bad in [-4, -1, 0, 2, 27, 62, 256] {
            for access in [false, true] {
                let error = resolve(ios_launch_policy(access), Some(bad), ACTIVE).unwrap_err();
                assert!(error.contains("preferred IOS"), "{error}");
            }
        }
    }

    #[test]
    fn ordinary_launch_keeps_the_original_reload_and_minimal_nand_behavior() {
        let normal = ios_launch_policy(false);
        for preferred in [28, 58, 61] {
            let PreparedIosLaunch(action) = resolve(normal, Some(preferred), ACTIVE).unwrap();
            assert_eq!(action, IosAction::Reload(preferred));
        }
        assert_eq!(resolve(normal, None, ACTIVE).unwrap().0, IosAction::Keep);
        assert!(
            resolve(
                normal,
                None,
                IosState {
                    version: 2,
                    ..ACTIVE
                }
            )
            .is_err()
        );
        for access in [true, false] {
            let request = IosLaunchPolicy {
                reload: false,
                ahb_access: access,
            };
            let want = if access {
                IosAction::Authorized(ACTIVE)
            } else {
                IosAction::Keep
            };
            assert_eq!(resolve(request, None, ACTIVE).unwrap().0, want);
        }
    }

    #[test]
    fn handoff_rechecks_authorization_and_ios_identity_after_quiescence() {
        let launch = resolve(ios_launch_policy(true), Some(58), ACTIVE).unwrap();
        assert!(launch.still_authorized(ACTIVE));
        for changed in [
            IosState {
                version: 57,
                ..ACTIVE
            },
            IosState {
                revision: 6175,
                ..ACTIVE
            },
            IosState {
                granted: false,
                ..ACTIVE
            },
        ] {
            assert!(!launch.still_authorized(changed));
        }
    }
}
