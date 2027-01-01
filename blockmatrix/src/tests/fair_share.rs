use super::*;

fn kept(all: &[(&str, u64)]) -> Shares {
    all.iter().copied().collect()
}

#[test]
fn one_gets_an_eighth_and_there_is_room_for_the_others() {
    let mut shares = kept(&[("a", 60), ("a", 40), ("b", 1)]);
    assert_eq!(
        (shares.all(), shares.of("a"), shares.of("c")),
        (101, 100, 0)
    );
    assert_eq!(shares.admit(&kept(&[("a", 1)]), 800), Err(NoRoom::ForYou));
    assert_eq!(shares.admit(&kept(&[("a", 0)]), 800), Ok(()));
    assert_eq!(shares.admit(&kept(&[("c", 100)]), 800), Ok(()));
    let two = kept(&[("c", 5), ("a", 5)]);
    assert_eq!(shares.admit(&two, 800), Err(NoRoom::ForYou));

    shares.remove("a", 30);
    assert_eq!(shares.admit(&kept(&[("a", 30)]), 800), Ok(()));
    shares.remove("a", 70);
    shares.remove("b", 1);
    assert_eq!(shares, Shares::default(), "nothing is left of anybody");
}

#[test]
fn eight_with_their_share_fill_it() {
    let full: Shares = ["a", "b", "c", "d", "e", "f", "g", "h"]
        .map(|whom| (whom, 100))
        .into_iter()
        .collect();
    let one_more = kept(&[("i", 1)]);
    assert_eq!(full.admit(&one_more, 800), Err(NoRoom::ForAnybody));
    assert_eq!(
        full.admit(&kept(&[("i", u64::MAX)]), 800),
        Err(NoRoom::ForAnybody)
    );
}
