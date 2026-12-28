// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

// STOQ Phase 5: Comprehensive Security Testing Suite
// Validates quantum-resistant crypto, certificate validation, and attack resilience

use std::net::Ipv6Addr;
use std::sync::Arc;
use stoq::transport::certificates::{CertificateConfig, CertificateManager, CertificateMode};
use stoq::transport::{Endpoint, StoqTransport, TransportConfig};
use tokio::time::{timeout, Duration};

// Import FALCON crypto traits if needed for signing
// pqcrypto_falcon is used when the quantum-resistant feature is enabled

mod quantum_crypto_tests {
    use super::*;

    #[tokio::test]
    async fn test_falcon_handshake() {
        println!("\n=== FALCON Quantum-Resistant Handshake Test ===");

        // Setup server with FALCON
        let server_config = TransportConfig {
            port: 0,
            enable_falcon_crypto: true,
            ..Default::default()
        };

        let server = Arc::new(StoqTransport::new(server_config).await.unwrap());
        let server_addr = server.local_addr().unwrap();

        // Server accept with FALCON verification
        let server_clone = Arc::clone(&server);
        let server_handle = tokio::spawn(async move {
            let conn = server_clone.accept().await.unwrap();

            assert!(server_clone.falcon_transport().is_some());
            let mut stream = conn.accept_stream().await.unwrap();
            assert_eq!(&stream.receive().await.unwrap()[..], b"hello");
            stream.send(b"FALCON secured").await.unwrap();
        });

        // Client with FALCON
        let client_config = TransportConfig {
            port: 0,
            enable_falcon_crypto: true,
            ..Default::default()
        };

        let client = Arc::new(StoqTransport::new(client_config).await.unwrap());
        let endpoint = Endpoint::new(Ipv6Addr::LOCALHOST, server_addr.port());
        let conn = client.connect(&endpoint).await.unwrap();

        // The other side learns of a stream when something is sent on it.
        let mut stream = conn.open_stream().await.unwrap();
        stream.send(b"hello").await.unwrap();
        let data = stream.receive().await.unwrap();
        assert_eq!(&data[..], b"FALCON secured");

        server_handle.await.unwrap();
    }

    #[tokio::test]
    async fn test_falcon_signature_verification() {
        let config = TransportConfig {
            port: 0,
            ..Default::default()
        };
        let transport = StoqTransport::new(config).await.unwrap();
        let signature = transport.falcon_sign(b"message").unwrap();
        assert!(signature.is_some(), "FALCON is on by default");
    }
}

mod certificate_tests {
    use super::*;

    #[tokio::test]
    async fn test_self_signed_certificates() {
        println!("\n=== Self-Signed Certificate Test ===");

        let cert_config = CertificateConfig {
            mode: CertificateMode::LocalhostTesting,
            ..Default::default()
        };

        let cert_manager = CertificateManager::new(cert_config).await.unwrap();

        // Verify self-signed cert was created
        let _server_config = cert_manager.server_crypto_config().await.unwrap();
        // ServerConfig is returned, not an Option
        // Just verify it was created successfully (no panic)
    }

    #[tokio::test]
    async fn test_certificate_rotation() {
        let cert_config = CertificateConfig {
            mode: CertificateMode::LocalhostTesting,
            ..Default::default()
        };

        let cert_manager = Arc::new(CertificateManager::new(cert_config).await.unwrap());

        // Get initial cert
        let _initial_config = cert_manager.server_crypto_config().await.unwrap();

        // Wait for potential rotation
        tokio::time::sleep(Duration::from_secs(2)).await;

        // Cert should still be valid
        let _new_config = cert_manager.server_crypto_config().await.unwrap();
        // Successfully got config without panic
    }
}

mod attack_resilience_tests {
    use super::*;

    #[tokio::test]
    async fn test_dos_mitigation() {
        println!("\n=== DoS Mitigation Test ===");

        let server_config = TransportConfig {
            port: 0,
            max_connections: Some(10),
            max_concurrent_streams: 5,
            ..Default::default()
        };

        let server = Arc::new(StoqTransport::new(server_config).await.unwrap());
        let server_addr = server.local_addr().unwrap();

        let accepting = tokio::spawn(async move {
            let mut accepted = Vec::new();
            while accepted.len() < 10 {
                accepted.push(server.accept().await.unwrap());
            }
            // Refusing goes on for as long as somebody waits for the next caller.
            let _ = timeout(Duration::from_secs(30), server.accept()).await;
            drop(accepted);
        });

        let endpoint = Endpoint::new(Ipv6Addr::LOCALHOST, server_addr.port());
        let (mut open, mut refused) = (Vec::new(), 0);
        for _ in 0..15 {
            let config = TransportConfig {
                port: 0,
                ..Default::default()
            };
            let client = StoqTransport::new(config).await.unwrap();
            match timeout(Duration::from_secs(5), client.connect(&endpoint)).await {
                Ok(Ok(connection)) => open.push((client, connection)),
                _ => refused += 1,
            }
        }
        accepting.abort();

        assert_eq!((open.len(), refused), (10, 5));
    }

    #[tokio::test]
    async fn test_malformed_packet_handling() {
        println!("\n=== Malformed Packet Handling Test ===");

        let config = TransportConfig {
            port: 0,
            ..Default::default()
        };
        let server = StoqTransport::new(config.clone()).await.unwrap();
        let port = server.local_addr().unwrap().port();
        let sender = std::net::UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        for size in [0, 1, 7, 64, 1200, 1452] {
            for first_byte in [0x00, 0x40, 0xc0, 0xff] {
                let mut packet = vec![0xa5; size];
                packet.iter_mut().take(1).for_each(|b| *b = first_byte);
                sender
                    .send_to(&packet, (Ipv6Addr::LOCALHOST, port))
                    .unwrap();
            }
        }

        // It ignores them and still lets a proper caller in.
        let client = StoqTransport::new(config).await.unwrap();
        let endpoint = Endpoint::new(Ipv6Addr::LOCALHOST, port);
        let (accepted, connected) = tokio::join!(server.accept(), client.connect(&endpoint));
        assert!(accepted.is_ok() && connected.is_ok());
        assert_eq!(server.active_connections(), 1);
    }
}

mod privacy_tests {
    use super::*;

    #[tokio::test]
    async fn test_connection_privacy() {
        println!("\n=== Connection Privacy Test ===");

        let config = TransportConfig {
            port: 0,
            ..Default::default()
        };
        // Privacy features are built-in to the transport

        let server = Arc::new(StoqTransport::new(config.clone()).await.unwrap());
        let server_addr = server.local_addr().unwrap();

        // Server that doesn't log sensitive data
        let server_clone = Arc::clone(&server);
        let server_handle = tokio::spawn(async move {
            let conn = server_clone.accept().await.unwrap();
            let mut stream = conn.accept_stream().await.unwrap();

            // Receive sensitive data
            let data = stream.receive().await.unwrap();

            // Verify we got data but don't log it
            assert!(!data.is_empty());

            // Send acknowledgment without echoing sensitive data
            stream.send(b"Received securely").await.unwrap();
        });

        // Client sends sensitive data
        let client = StoqTransport::new(config).await.unwrap();
        let endpoint = Endpoint::new(Ipv6Addr::LOCALHOST, server_addr.port());
        let conn = client.connect(&endpoint).await.unwrap();
        let mut stream = conn.open_stream().await.unwrap();

        stream.send(b"Sensitive: API_KEY=secret123").await.unwrap();
        let response = stream.receive().await.unwrap();
        assert_eq!(&response[..], b"Received securely");

        server_handle.await.unwrap();
    }
}

#[cfg(test)]
mod security_test_utils {
    use super::*;

    #[allow(dead_code)]
    pub async fn create_secure_transport_pair() -> (Arc<StoqTransport>, Arc<StoqTransport>) {
        let server_config = TransportConfig {
            port: 0,
            enable_falcon_crypto: true,
            ..Default::default()
        };

        let server = Arc::new(StoqTransport::new(server_config).await.unwrap());

        let client_config = TransportConfig {
            port: 0,
            enable_falcon_crypto: true,
            ..Default::default()
        };

        let client = Arc::new(StoqTransport::new(client_config).await.unwrap());

        (server, client)
    }
}
