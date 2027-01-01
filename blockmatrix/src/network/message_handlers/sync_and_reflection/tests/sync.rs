use super::*;

#[test]
fn only_a_heartbeat_of_our_network_is_heard() {
    let heartbeat = |network: &str| MatrixMessage::ReflectorHeartbeat {
        network_id: network.into(),
        block_height: 1,
        health_score: 1.0,
    };
    assert!(concerns_us(&heartbeat("mesh"), "mesh"));
    assert!(!concerns_us(&heartbeat("another"), "mesh"));
    let genesis = MatrixMessage::GenesisResponse {
        network_id: "mesh".into(),
        genesis_block_json: "{}".into(),
    };
    assert!(!concerns_us(&genesis, "mesh"), "nobody asked for it");
}
