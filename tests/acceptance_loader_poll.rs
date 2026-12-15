#[path = "../src/acceptance/loader_poll.rs"]
mod loader_poll;

use core::cell::Cell;
use loader_poll::poll_loader;

#[test]
fn pending_loader_yields_until_the_worker_reports_success() {
    let yields = Cell::new(0);
    let result = poll_loader(
        5,
        || Ok::<_, ()>((yields.get() >= 2).then_some(42)),
        || yields.set(yields.get() + 1),
    );
    assert_eq!(result, Ok(Some(42)));
    assert_eq!(yields.get(), 2);
}

#[test]
fn loader_error_stops_the_poll_and_never_waits_again() {
    let yields = Cell::new(0);
    let result = poll_loader(
        5,
        || {
            if yields.get() == 0 {
                Ok(None::<u32>)
            } else {
                Err("read failed")
            }
        },
        || yields.set(yields.get() + 1),
    );
    assert_eq!(result, Err("read failed"));
    assert_eq!(yields.get(), 1);
}

#[test]
fn loader_poll_has_a_fixed_limit_when_no_result_arrives() {
    let polls = Cell::new(0);
    let yields = Cell::new(0);
    let result = poll_loader(
        3,
        || {
            polls.set(polls.get() + 1);
            Ok::<_, ()>(None::<u32>)
        },
        || yields.set(yields.get() + 1),
    );
    assert_eq!(result, Ok(None));
    assert_eq!((polls.get(), yields.get()), (3, 2));
}
