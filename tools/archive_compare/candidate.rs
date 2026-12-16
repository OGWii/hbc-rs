use hbc_rs::archive::{ZipArchive, ZipError, validate_archive_path};
use hbc_rs::theme::{MAX_THEME_ENTRIES, ThemePackage, ThemePackageError};
use hbc_rs::wiiload_zip::{
    WIILOAD_ZIP_MAX_ENTRIES, WiiloadZipClassification, WiiloadZipKind, classify_received_zip,
};
use std::io::Read;

fn hex(data: Vec<u8>) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(data.len() * 2);
    for byte in data {
        write!(output, "{byte:02x}").unwrap();
    }
    output
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut data = Vec::new();
    std::io::stdin().read_to_end(&mut data).unwrap();
    let archive = ZipArchive::parse(&data).unwrap();
    let count = archive.entries().len();
    let category = args.next().unwrap();
    if category == "path" {
        let name = args.next().expect("one path");
        assert!(args.next().is_none());
        assert!(archive.entry(&name).is_some());
        println!("V {}", u8::from(validate_archive_path(&name).is_ok()));
        return;
    }
    if category == "bundle" {
        let limited = ZipArchive::parse_limited(&data, WIILOAD_ZIP_MAX_ENTRIES);
        if count > WIILOAD_ZIP_MAX_ENTRIES {
            assert_eq!(limited, Err(ZipError::TooManyEntries));
        } else {
            assert_eq!(limited.unwrap(), archive);
        }
        match classify_received_zip(&data) {
            Ok(WiiloadZipClassification::App {
                directory,
                kind,
                extraction,
            }) => {
                assert_eq!(kind, WiiloadZipKind::Theme);
                println!("A {count} {directory} {}", extraction.total_bytes());
            }
            Err(_) => println!("A {count} - 0"),
            Ok(_) => panic!("nested theme is not a root-level theme"),
        }
        return;
    }
    let theme = if category == "theme" {
        let limited = ZipArchive::parse_limited(&data, MAX_THEME_ENTRIES);
        let parsed = ThemePackage::parse(&data);
        match &parsed {
            Ok(_) => assert_eq!(limited.unwrap(), archive),
            Err(ThemePackageError::InvalidEntryCount) => {
                assert!(limited.unwrap().entries().is_empty())
            }
            Err(ThemePackageError::InvalidArchive(ZipError::TooManyEntries)) => {
                assert_eq!(limited, Err(ZipError::TooManyEntries));
            }
            Err(ThemePackageError::InvalidEntry) => assert_eq!(limited.unwrap(), archive),
            Err(other) => panic!("unexpected theme error {other:?}"),
        }
        println!("T {count} {}", u8::from(parsed.is_ok()));
        parsed.ok()
    } else {
        None
    };
    if count == 0 {
        return;
    }
    println!("P {count}");
    for (i, entry) in archive.entries().iter().enumerate() {
        println!(
            "E {i} {} {} {} {} {} {} {} {}",
            entry.name,
            u8::from(entry.is_directory),
            entry.flags,
            entry.compression_method,
            entry.crc32,
            entry.compressed_size,
            entry.uncompressed_size,
            entry.local_header_offset
        );
        if !entry.is_directory {
            let value = archive.extract(&data, &entry.name, entry.uncompressed_size as usize);
            println!("X {} {}", entry.name, hex(value.unwrap()));
        }
    }
    if let Some(package) = &theme {
        println!("N {}", package.theme_xml_name());
    }
    for name in args {
        match archive.entry(&name) {
            Some(entry) => println!("Q {name} {}", entry.local_header_offset),
            None => println!("Q {name} -"),
        }
        if let Some(package) = &theme {
            match package.extract_file(&data, &name, 1024) {
                Ok(bytes) => println!("F {name} {}", hex(bytes)),
                Err(ThemePackageError::InvalidEntry) => println!("F {name} -"),
                Err(other) => panic!("unexpected extract error {other:?}"),
            }
        }
    }
}
