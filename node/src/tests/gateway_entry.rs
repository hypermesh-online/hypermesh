// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use clap::Parser;

#[tokio::test]
async fn a_name_that_is_not_found_does_not_keep_a_node_that_joined_before() {
    let folder = tempfile::tempdir().expect("test: folder");
    // RFC 6761: nobody has this name.
    let gateway = "gateway.invalid:8443";
    let cli = || Cli::try_parse_from(["hypermesh", "--gateway", gateway]).expect("test: options");
    let joined = |cli: &Cli| cli.bootstrap.clone();

    let mut first = cli();
    assert!(enter(&mut first, folder.path()).await.is_err());

    let entry = GatewayEntry {
        network_id: "mesh".into(),
        node_id: "ab".repeat(32),
        stoq_endpoint: "node.invalid:9292".into(),
    };
    let address = "[2001:db8::7]:9292".parse().expect("test: address");
    let way = Way::of(&first, gateway.into(), folder.path().join(FILE));
    let way = way.expect("test: way");
    way.remember(&entry, address).expect("test: remembers");

    let mut again = cli();
    let entered = enter(&mut again, folder.path()).await;
    entered.expect("test: goes by what it knows");
    assert_eq!(joined(&again), [format!("{}@{address}", entry.node_id)]);
    assert_eq!(again.network_id, "mesh");
}

/// Read the head of a request, and leave what comes after it.
async fn hear_head(request: &mut quinn::RecvStream) {
    let mut start = [0; 2];
    request.read_exact(&mut start).await.expect("test: head");
    let [kind, mut length] = start.map(usize::from);
    assert_eq!(kind, 1, "a HEADERS frame");
    if length >= 0x40 {
        let mut more = [0];
        request.read_exact(&mut more).await.expect("test: length");
        length = (length & 0x3f) << 8 | usize::from(more[0]);
    }
    let mut head = vec![0; length];
    request.read_exact(&mut head).await.expect("test: head");
}

/// A gateway that answers as soon as it has heard the head of a request, and says that it needs no
/// more. It takes so few bytes ahead that the caller cannot have said all by then.
async fn hasty_gateway(entry: &GatewayEntry, certificate: &Path) -> quinn::Endpoint {
    let made = rcgen::generate_simple_self_signed(["::1".to_string()]).expect("test: certificate");
    std::fs::write(certificate, made.cert.pem()).expect("test: certificate");
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(made.key_pair.serialize_der());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("test: TLS 1.3")
        .with_no_client_auth()
        .with_single_cert(vec![made.cert.der().clone()], key.into())
        .expect("test: key");
    tls.alpn_protocols = vec![b"h3".to_vec()];
    let tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls).expect("test: QUIC");
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(tls));
    let mut transport = quinn::TransportConfig::default();
    transport.stream_receive_window(4u32.into());
    config.transport_config(Arc::new(transport));
    let own = "[::1]:0".parse().expect("test: address");
    let endpoint = quinn::Endpoint::server(config, own).expect("test: endpoint");

    let json = serde_json::to_vec(entry).expect("test: entry");
    let length = u16::try_from(json.len()).expect("test: length") | 0x4000;
    // HEADERS with `:status 200` alone, and DATA.
    let mut answer = vec![1, 3, 0, 0, 0xd9, 0];
    answer.extend(length.to_be_bytes());
    answer.extend(json);
    let accepting = endpoint.clone();
    tokio::spawn(async move {
        let caller = accepting.accept().await.expect("test: caller");
        let caller = caller.await.expect("test: connection");
        let settings = caller.clone();
        tokio::spawn(async move {
            while let Ok(mut stream) = settings.accept_uni().await {
                tokio::spawn(async move { stream.read_to_end(1024).await });
            }
        });
        let (mut said, mut request) = caller.accept_bi().await.expect("test: request");
        hear_head(&mut request).await;
        said.write_all(&answer).await.expect("test: answer");
        said.finish().expect("test: end");
        request.stop(0u32.into()).expect("test: enough");
        caller.closed().await;
    });
    endpoint
}

#[tokio::test]
async fn an_answer_counts_although_the_gateway_did_not_hear_the_question_out() {
    let folder = tempfile::tempdir().expect("test: folder");
    let certificate = folder.path().join("gateway.crt");
    let entry = GatewayEntry {
        network_id: "mesh".into(),
        node_id: "ab".repeat(32),
        stoq_endpoint: "[2001:db8::7]:9292".into(),
    };
    let gateway = hasty_gateway(&entry, &certificate).await;
    let address = gateway.local_addr().expect("test: address").to_string();
    let answer = tokio::time::timeout(TIMEOUT, ask(&address, Some(&certificate))).await;
    let answer = answer.expect("test: in time").expect("test: an answer");
    assert_eq!(answer.node_id, entry.node_id);
}
