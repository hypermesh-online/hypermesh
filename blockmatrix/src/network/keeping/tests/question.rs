use super::*;

fn shard(seed: u8) -> ([u8; 32], Vec<u8>) {
    let data = vec![seed; 4000];
    (*blake3::hash(&data).as_bytes(), data)
}

#[tokio::test]
async fn a_node_says_what_it_keeps_and_proves_it() {
    let store = ShardStore::new();
    let [(a, data), (b, _)] = [shard(1), shard(2)];
    store
        .store_for_peer(ContentHash(a), &data, "p")
        .expect("test: room");
    let here = ShardQuestion::Here(vec![a, b]).answer("q", &store).await;
    assert_eq!(here.expect("test: an answer").here, [true, false]);

    let errand = |prove, release| {
        ShardQuestion::Kept(Errand {
            keep: vec![a, b],
            prove,
            nonce: [7; 32],
            release,
        })
    };
    let answer = errand(vec![0, 1], vec![]).answer("p", &store).await;
    let answer = answer.expect("test: an answer");
    assert_eq!(answer.here, [true, false]);
    assert_eq!(answer.proofs[0], proof(&[7; 32], &data));
    assert_ne!(answer.proofs[0], proof(&[8; 32], &data));
    let other = errand(vec![], vec![]).answer("q", &store).await;
    assert_eq!(
        other.expect("test: an answer").here,
        [false, false],
        "not kept for q"
    );

    let released = errand(vec![], vec![a]).answer("p", &store).await;
    assert_eq!(released.expect("test: an answer").here, [false, false]);
    assert_eq!(store.count().await, 0);
}

#[tokio::test]
async fn a_question_that_asks_too_much_is_not_answered() {
    let store = ShardStore::new();
    let many = ShardQuestion::Here(vec![[0; 32]; SHARDS + 1]);
    assert!(many.answer("p", &store).await.is_err());
    let errand = Errand {
        prove: vec![0; PROOFS + 1],
        ..Errand::default()
    };
    assert!(ShardQuestion::Kept(errand)
        .answer("p", &store)
        .await
        .is_err());
}

#[test]
fn the_longest_question_may_be_sent() {
    let errand = Errand {
        keep: vec![[1; 32]; SHARDS],
        prove: vec![0; PROOFS],
        nonce: [7; 32],
        release: Vec::new(),
    };
    let question = bincode::serialize(&ShardQuestion::Kept(errand)).expect("test: bytes");
    let most = crate::network::message_handlers::largest_message(SHARD_QUESTION_TAG);
    assert!(question.len() < most, "{} of {most}", question.len());
}
