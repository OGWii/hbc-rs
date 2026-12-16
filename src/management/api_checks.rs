//! Local path and transaction policy checks. No filesystem callback is used.
use super::{
    AppInstallPaths, DirectoryCommitError, commit_staged_directory, plan_app_deletion,
    rollback_staged_directory,
};
use crate::archive::ArchivePathError;
use alloc::{format, string::ToString};

type Outcome = Result<(), &'static str>;

pub(crate) fn deletion_names() -> Outcome {
    for name in ["Demo", "demo", "Two Words", "Café", "日本", "release-2.0"] {
        match plan_app_deletion(name) {
            Ok(plan) if plan.directory == name => {}
            _ => return Err("ordinary selected folder spelling"),
        }
    }
    for (name, expected) in [
        ("", ArchivePathError::Empty),
        ("../other", ArchivePathError::InvalidComponent),
        ("demo/nested", ArchivePathError::InvalidComponent),
        (".hidden", ArchivePathError::InvalidComponent),
        ("demo.", ArchivePathError::InvalidComponent),
        ("demo ", ArchivePathError::InvalidComponent),
        (r"demo\nested", ArchivePathError::UnsupportedSeparator),
        ("C:", ArchivePathError::InvalidComponent),
        (".draft", ArchivePathError::InvalidComponent),
        ("unit.", ArchivePathError::InvalidComponent),
        ("unit ", ArchivePathError::InvalidComponent),
        ("outer/inner", ArchivePathError::InvalidComponent),
        (r"outer\inner", ArchivePathError::UnsupportedSeparator),
        ("Drive:", ArchivePathError::InvalidComponent),
    ] {
        if plan_app_deletion(name) != Err(expected) {
            return Err("invalid immediate app folder spelling");
        }
    }
    Ok(())
}

pub(crate) fn artifact_names() -> Outcome {
    for directory in [
        "Demo".to_string(),
        "a".repeat(243),
        format!("{}x", "é".repeat(121)),
    ] {
        let paths = AppInstallPaths::new(&directory).map_err(|_| "valid install path")?;
        if paths.target != format!("apps/{directory}") {
            return Err("target spelling");
        }
        for artifact in [paths.stage, paths.backup] {
            let component = artifact.strip_prefix("apps/").ok_or("artifact root")?;
            if component.len() > 255
                || AppInstallPaths::artifact_directory(component) != Some(directory.as_str())
            {
                return Err("stage and backup spelling or component budget");
            }
        }
    }
    for suffix in [".hbc-stage", ".hbc-backup"] {
        let artifact = format!(".{}{suffix}", "é".repeat(122));
        if AppInstallPaths::artifact_directory(&artifact).is_some() {
            return Err("over-budget Unicode artifact must not enter recovery");
        }
    }
    for artifact in [
        "Demo.hbc-stage".to_string(),
        ".Demo.hbc-tmp".to_string(),
        "..hbc-backup".to_string(),
        "..draft.hbc-stage".to_string(),
        ".unit .hbc-backup".to_string(),
    ] {
        if AppInstallPaths::artifact_directory(&artifact).is_some() {
            return Err("invalid artifact is not a generated install name");
        }
    }
    Ok(())
}

const TARGET: &str = "app current";
const STAGE: &str = "app prepared";
const BACKUP: &str = "app retained";
type Step = (&'static str, &'static str, Outcome);

fn next_step(trace: &[Step], calls: &mut usize, from: &str, to: &str) -> Outcome {
    let index = *calls;
    *calls += 1;
    let Some((old, new, result)) = trace.get(index) else {
        return Err("unexpected callback count");
    };
    if (from, to) != (*old, *new) {
        return Err("unexpected callback paths");
    }
    *result
}

pub(crate) fn commit_callbacks() -> Outcome {
    for (previous, trace, expected) in [
        (false, &[(STAGE, TARGET, Ok(()))][..], Ok(())),
        (
            false,
            &[(STAGE, TARGET, Err("install"))][..],
            Err(DirectoryCommitError::Install("install")),
        ),
        (
            true,
            &[(TARGET, BACKUP, Ok(())), (STAGE, TARGET, Ok(()))][..],
            Ok(()),
        ),
        (
            true,
            &[(TARGET, BACKUP, Err("backup"))][..],
            Err(DirectoryCommitError::Install("backup")),
        ),
        (
            true,
            &[
                (TARGET, BACKUP, Ok(())),
                (STAGE, TARGET, Err("install")),
                (BACKUP, TARGET, Ok(())),
            ][..],
            Err(DirectoryCommitError::Install("install")),
        ),
        (
            true,
            &[
                (TARGET, BACKUP, Ok(())),
                (STAGE, TARGET, Err("install")),
                (BACKUP, TARGET, Err("restore")),
            ][..],
            Err(DirectoryCommitError::Restore {
                install: "install",
                restore: "restore",
            }),
        ),
    ] {
        let mut calls = 0;
        let actual = commit_staged_directory(previous, TARGET, STAGE, BACKUP, |old, new| {
            next_step(trace, &mut calls, old, new)
        });
        if calls != trace.len() || actual != expected {
            return Err("commit callback order or error");
        }
    }
    Ok(())
}

pub(crate) fn rollback_callbacks() -> Outcome {
    for (previous, trace, expected) in [
        (false, &[(TARGET, STAGE, Ok(()))][..], Ok(())),
        (
            true,
            &[(TARGET, STAGE, Ok(())), (BACKUP, TARGET, Ok(()))][..],
            Ok(()),
        ),
        (
            true,
            &[(TARGET, STAGE, Err("stage unavailable"))][..],
            Err("stage unavailable"),
        ),
        (
            true,
            &[
                (TARGET, STAGE, Ok(())),
                (BACKUP, TARGET, Err("backup unavailable")),
            ][..],
            Err("backup unavailable"),
        ),
    ] {
        let mut calls = 0;
        let actual = rollback_staged_directory(previous, TARGET, STAGE, BACKUP, |old, new| {
            next_step(trace, &mut calls, old, new)
        });
        if calls != trace.len() || actual != expected {
            return Err("rollback callback order or error");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn exact_app_deletion_name_policy() {
        super::deletion_names().unwrap();
    }
    #[test]
    fn recognizes_only_names_generated_by_valid_installs() {
        super::artifact_names().unwrap();
    }
    #[test]
    fn exact_commit_callbacks_cover_all_results() {
        super::commit_callbacks().unwrap();
    }
    #[test]
    fn exact_rollback_callbacks_cover_all_results() {
        super::rollback_callbacks().unwrap();
    }
}
