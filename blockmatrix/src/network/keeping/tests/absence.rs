use super::*;

#[test]
fn absence_adds_up_over_restarts_and_ends_with_an_answer() {
    let dir = tempfile::tempdir().expect("test: folder");
    let peers = ["b".to_string(), "c".to_string()];
    let limit = Duration::from_secs(10);
    let mut absences = Absences::in_data_dir(dir.path());
    absences.note(Duration::from_millis(5_500), peers.iter(), |peer| {
        peer == "c"
    });
    assert!(!absences.reached("b", limit) && !absences.reached("c", limit));

    let mut absences = Absences::in_data_dir(dir.path());
    absences.note(Duration::from_secs(5), peers.iter(), |peer| peer == "c");
    assert!(absences.reached("b", limit) && !absences.reached("c", limit));

    absences.note(Duration::from_secs(5), peers.iter(), |_| true);
    assert!(!absences.reached("b", limit));
    assert!(
        !absences.reached("b", Duration::from_secs(1)),
        "it starts at nothing again"
    );
}
