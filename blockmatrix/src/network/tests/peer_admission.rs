use super::*;

const YOUNG: Option<Duration> = Some(Duration::from_secs(1));

#[test]
fn both_ends_of_a_simultaneous_dial_keep_the_same_connection() {
    // Connection X is opened by "a", connection Y by "b". Whatever order they
    // complete in on either end, X survives on both.
    let a_keeps_x_over_y = keeps_current("a", "b", false, YOUNG);
    let b_keeps_x_over_y = keeps_current("b", "a", true, YOUNG);
    assert!(a_keeps_x_over_y && b_keeps_x_over_y);

    let a_keeps_y_over_x = keeps_current("a", "b", true, YOUNG);
    let b_keeps_y_over_x = keeps_current("b", "a", false, YOUNG);
    assert!(!a_keeps_y_over_x && !b_keeps_y_over_x);
}

#[test]
fn a_reconnect_replaces_an_established_connection() {
    for dialled in [true, false] {
        assert!(!keeps_current(
            "a",
            "b",
            dialled,
            Some(SIMULTANEOUS_DIAL_WINDOW)
        ));
        assert!(!keeps_current(
            "b",
            "a",
            dialled,
            Some(SIMULTANEOUS_DIAL_WINDOW)
        ));
    }
}

#[test]
fn an_unauthenticated_connection_is_always_replaced() {
    assert!(!keeps_current("a", "b", false, None));
}
