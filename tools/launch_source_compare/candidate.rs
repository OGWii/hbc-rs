use super::{LaunchSource, launch_blob_bounds};
use core::fmt::Write;
use std::io::{self, BufRead, Read};

#[test]
fn observe() {
    let case = std::env::var("HBC_COMPARE_CASE").unwrap();
    let mut report = String::new();
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let line = line.unwrap();
        match case.as_str() {
            "launch-source-bounds" => {
                let v: Vec<usize> = line
                    .split_ascii_whitespace()
                    .map(|field| field.parse().unwrap())
                    .collect();
                let [low, high, count] = v.try_into().unwrap();
                let current = launch_blob_bounds(low, high, count).map_or(0, |range| range.start);
                writeln!(
                    report,
                    "{} {current} {} {high}",
                    i + 1,
                    if current == 0 { high } else { current }
                )
                .unwrap();
            }
            "launch-source-payload" => {
                let (path, len) = line.split_once(' ').unwrap();
                let mut bytes = LaunchSource::try_allocate(len.parse().unwrap()).unwrap();
                std::fs::File::open(path)
                    .unwrap()
                    .read_exact(bytes.as_mut_slice())
                    .unwrap();
                let owned = bytes.try_into_vec().unwrap();
                let pointer = owned.as_ptr();
                let source = LaunchSource::from_vec(owned);
                assert_eq!(source.as_slice().as_ptr(), pointer);
                write!(report, "{} ", i + 1).unwrap();
                for value in source.as_slice() {
                    write!(report, "{value:02x}").unwrap();
                }
                report.push('\n');
            }
            _ => panic!("unknown comparison"),
        }
    }
    std::fs::write(case, report).unwrap();
}
