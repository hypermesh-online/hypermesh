use super::*;

#[test]
fn records_survive_and_a_made_up_id_stays_in_the_folder() {
    let dir = tempfile::tempdir().expect("test: folder");
    let folder = dir.path().join("records");
    let files = RecordFiles::new(Some(folder.clone()));
    assert!(files.read::<String>().is_empty(), "no folder yet");
    for id in ["one", "../../outside", "one"] {
        files
            .write(id, &format!("text of {id}"))
            .expect("test: write");
    }
    std::fs::write(folder.join("spoilt.json"), b"{").expect("test: write");

    let mut read = RecordFiles::new(Some(folder)).read::<String>();
    read.sort();
    assert_eq!(read, ["text of ../../outside", "text of one"]);
    let beside = std::fs::read_dir(dir.path()).expect("test: list").count();
    assert_eq!(beside, 1, "nothing was written beside the folder");

    files.remove("one").expect("test: remove");
    assert_eq!(files.read::<String>(), ["text of ../../outside"]);
    assert!(files.remove("one").is_err());
}

#[test]
fn without_a_folder_nothing_is_kept() {
    let files = RecordFiles::new(None);
    files.write("one", &1).expect("test: write");
    files.remove("one").expect("test: remove");
    assert!(files.read::<u32>().is_empty());
}
