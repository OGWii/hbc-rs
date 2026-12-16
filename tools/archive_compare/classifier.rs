use hbc_rs::{
    archive::ZipArchive,
    management::ExtractionOperation,
    wiiload_zip::{WiiloadZipClassification, WiiloadZipKind, classify_received_zip},
};
use std::io::Read;

fn main() {
    let mut args = std::env::args().skip(1);
    let expected_kind = args.next().unwrap();
    assert!(args.next().is_none());
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).unwrap();
    match classify_received_zip(&bytes) {
        Ok(WiiloadZipClassification::App {
            directory,
            kind,
            extraction,
        }) => {
            let suffix = match kind {
                WiiloadZipKind::Dol => "boot.dol",
                WiiloadZipKind::Elf => "boot.elf",
                WiiloadZipKind::Theme => "theme.zip",
            };
            assert_eq!(suffix, expected_kind);
            let prefix = format!("{directory}/");
            let archive = ZipArchive::parse(&bytes).unwrap();
            let mut saw_artifact = false;
            let mut size = 0;
            for operation in extraction.operations() {
                if let ExtractionOperation::WriteFile {
                    path,
                    archive_name,
                    size: n,
                } = operation
                {
                    assert_eq!(archive_name, &format!("{prefix}{path}"));
                    assert_eq!(
                        u64::from(archive.entry(archive_name).unwrap().uncompressed_size),
                        *n
                    );
                    saw_artifact |= path.eq_ignore_ascii_case(suffix);
                    size += n;
                }
            }
            assert!(saw_artifact);
            assert_eq!(extraction.total_bytes(), size);
            println!("app {directory} {size}");
        }
        Ok(WiiloadZipClassification::Theme { package }) => {
            assert_eq!(expected_kind, "root");
            assert_eq!(package.metadata.description.as_deref(), Some("Fixture"));
            println!("theme {}", package.theme_xml_name());
        }
        Err(_) => {
            assert_eq!(expected_kind, "rejected");
            println!("rejected");
        }
    }
}
