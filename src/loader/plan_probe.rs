//! Check load-plan metadata without addressing or writing executable memory.
use super::{LoadPlan, LoadSegment, ParseError, validate_load_plan};

pub(crate) fn check_supplied_plan() -> Result<(), &'static str> {
    const BYTES: [u8; 8] = [b'p', b'l', b'a', b'n', b'd', b'a', b't', b'a'];
    const FILE: ParseError = ParseError::InvalidSegment("invalid segment file range");
    const DESTINATION: ParseError =
        ParseError::InvalidSegment("destination outside allowed memory");
    const ENTRY: ParseError =
        ParseError::InvalidFormat("entry point is outside executable segments");

    // All addresses in this fixture are abstract integers. This probe never
    // casts one to a pointer or invokes a loader.
    let allowed = 100..140;
    let base = LoadPlan {
        segments: alloc::vec![
            LoadSegment {
                file_range: 0..4,
                address: 100,
                file_size: 4,
                memory_size: 4,
                executable: true,
            },
            LoadSegment {
                file_range: 4..8,
                address: 112,
                file_size: 4,
                memory_size: 4,
                executable: false,
            },
            LoadSegment {
                file_range: 8..8,
                address: 120,
                file_size: 0,
                memory_size: 4,
                executable: false,
            },
        ],
        bss: Some(136..140),
        entry: 100,
    };

    let base_check = |plan: &LoadPlan| validate_load_plan(&BYTES, plan, &allowed);
    if base_check(&base) != Ok(()) {
        return Err("valid code, data, zero fill and boundary BSS");
    }
    for (offset, expected) in [
        (99, Err(ENTRY)),
        (103, Ok(())),
        (104, Err(ENTRY)),
        (112, Err(ENTRY)),
    ] {
        let mut plan = base.clone();
        plan.entry = offset;
        if base_check(&plan) != expected {
            return Err("half-open executable membership and non-executable data");
        }
    }

    for (file_range, file_size, memory_size) in [(0..3, 4, 4), (5..9, 4, 4), (0..4, 4, 3)] {
        let mut plan = base.clone();
        let text = &mut plan.segments[0];
        text.file_range = file_range;
        text.file_size = file_size;
        text.memory_size = memory_size;
        if base_check(&plan) != Err(FILE) {
            return Err("file span, file length or memory length");
        }
    }

    let mut plan = base.clone();
    let source = &mut plan.segments[0].file_range;
    *source = source.end..source.start;
    if base_check(&plan) != Err(ParseError::OutOfBounds) {
        return Err("source order");
    }

    let mut plan = base.clone();
    plan.segments[2].address = 138;
    if base_check(&plan) != Err(DESTINATION) {
        return Err("destination remains within the supplied range");
    }
    let mut plan = base.clone();
    plan.segments[2].memory_size = 0;
    if base_check(&plan) != Err(ParseError::InvalidSegment("empty load segment")) {
        return Err("empty destination does not become an operation");
    }
    let mut plan = base.clone();
    plan.bss = Some(136..141);
    if base_check(&plan) != Err(DESTINATION) {
        return Err("BSS end remains within the supplied range");
    }
    let mut plan = base.clone();
    plan.bss = base.bss.as_ref().map(|r| r.end..r.start);
    if base_check(&plan) != Err(ParseError::InvalidSegment("reversed BSS range")) {
        return Err("BSS order");
    }
    let mut plan = base.clone();
    plan.bss = Some(136..136);
    if base_check(&plan) != Ok(()) {
        return Err("empty BSS may be an explicit no-op");
    }
    let mut plan = base.clone();
    plan.segments.clear();
    if base_check(&plan) != Err(ParseError::InvalidFormat("load plan has no segments")) {
        return Err("a plan needs at least one segment");
    }
    if validate_load_plan(&BYTES, &base, &(100..100))
        != Err(ParseError::InvalidSegment("empty allowed memory range"))
    {
        return Err("an empty allowable range is invalid");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn supplied_plan_checks_sources_destinations_bss_and_executable_membership() {
        assert_eq!(super::check_supplied_plan(), Ok(()));
    }
}
