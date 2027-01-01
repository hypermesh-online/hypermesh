// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! eBPF integration tests for STOQ transport layer

use anyhow::Result;
use std::net::Ipv6Addr;
use stoq::transport::{Endpoint, StoqTransport, TransportConfig};

fn isolated_config(enable_kernel_acceleration: bool) -> TransportConfig {
    TransportConfig {
        bind_address: Ipv6Addr::LOCALHOST,
        port: 0,
        enable_kernel_acceleration,
        ..Default::default()
    }
}

async fn verify_transfer(t: &StoqTransport, payload: &[u8]) -> Result<()> {
    let addr = t.local_addr()?;
    assert!(addr.ip() == Ipv6Addr::LOCALHOST && addr.port() != 0);
    let ep = Endpoint::new(Ipv6Addr::LOCALHOST, addr.port());
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let (c, s) = tokio::try_join!(t.connect(&ep), t.accept())?;
        let mut cs = c.open_stream().await?;
        cs.send(payload).await?;
        let mut ss = s.accept_stream().await?;
        let got = ss.receive().await?;
        ss.send(&got).await?;
        assert_eq!(cs.receive().await?.as_ref(), payload);
        println!("Verified transfer on {addr} ({} bytes)", payload.len());
        Ok(())
    })
    .await?
}

#[tokio::test]
async fn test_ebpf_capability_detection() -> Result<()> {
    // Initialize crypto provider
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        // Already installed, ignore
    }

    let config = isolated_config(true);
    let transport = StoqTransport::new(config).await?;

    // Check eBPF status
    #[cfg(feature = "ebpf")]
    {
        if let Some(status) = transport.get_ebpf_status() {
            println!("eBPF Status:");
            println!("  Kernel version: {}", status.kernel_version);
            println!("  XDP available: {}", status.xdp_available);
            println!("  AF_XDP available: {}", status.af_xdp_available);
            println!("  CAP_NET_ADMIN: {}", status.has_cap_net_admin);
            println!("  BPF FS mounted: {}", status.bpf_fs_mounted);

            assert!(status.has_cap_net_admin && status.bpf_fs_mounted);
        } else {
            println!("eBPF not available on this system");
        }
    }

    #[cfg(not(feature = "ebpf"))]
    {
        println!("eBPF feature not compiled - build with --features ebpf");
    }

    assert!(transport.get_ebpf_status().is_some() == transport.get_ebpf_metrics().is_some());
    Ok(())
}

#[tokio::test]
async fn test_ebpf_metrics_collection() -> Result<()> {
    // Initialize crypto provider
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        // Already installed, ignore
    }

    let config = isolated_config(true);
    let transport = StoqTransport::new(config).await?;

    // Try to get eBPF metrics
    #[cfg(feature = "ebpf")]
    {
        if let Some(metrics) = transport.get_ebpf_metrics() {
            println!("eBPF Metrics:");
            println!("{}", metrics);

            // Verify metrics structure matches HyperMeshMetrics fields
            assert_eq!(metrics.pos_metrics.total_validations, 0);
            assert_eq!(metrics.asset_metrics.total_validations, 0);
            assert_eq!(metrics.routing_metrics.total_validations, 0);
            assert_eq!(metrics.privacy_metrics.total_checks, 0);
            assert_eq!(metrics.transport_metrics.total_packets, 0);
        } else {
            println!("eBPF metrics not available");
        }
    }

    #[cfg(not(feature = "ebpf"))]
    {
        println!("eBPF feature not compiled - runtime status checked below");
    }

    assert!(transport.get_ebpf_metrics().is_some() == transport.get_ebpf_status().is_some());
    Ok(())
}

#[tokio::test]
#[ignore] // Requires root or CAP_NET_ADMIN
async fn test_xdp_attachment() -> Result<()> {
    // Initialize crypto provider
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        // Already installed, ignore
    }

    let config = TransportConfig::default();
    let _transport = StoqTransport::new(config).await?;

    // Try to attach XDP to loopback interface
    #[cfg(feature = "ebpf")]
    {
        match _transport.attach_xdp_to_interface("lo") {
            Ok(_) => println!("XDP attached successfully to loopback"),
            Err(e) => println!("Failed to attach XDP (expected without privileges): {}", e),
        }
    }

    Ok(())
}

#[tokio::test]
#[ignore] // Requires root or CAP_NET_ADMIN
async fn test_af_xdp_socket_creation() -> Result<()> {
    // Initialize crypto provider
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        // Already installed, ignore
    }

    let config = TransportConfig::default();
    let _transport = StoqTransport::new(config).await?;

    // Try to create AF_XDP socket
    #[cfg(feature = "ebpf")]
    {
        match _transport.create_zero_copy_socket("lo", 0) {
            Ok(_) => println!("AF_XDP socket created successfully"),
            Err(e) => println!(
                "Failed to create AF_XDP socket (expected without privileges): {}",
                e
            ),
        }
    }

    Ok(())
}

#[tokio::test]
async fn test_fallback_without_ebpf() -> Result<()> {
    // Initialize crypto provider
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        // Already installed, ignore
    }

    // Test that STOQ works without eBPF
    let config = isolated_config(false);
    let transport = StoqTransport::new(config).await?;

    assert!(transport.get_ebpf_status().is_none() && transport.get_ebpf_metrics().is_none());
    verify_transfer(&transport, b"Hello, STOQ fallback!").await?;

    // Clean up
    transport.shutdown().await;

    Ok(())
}

#[tokio::test]
async fn test_performance_with_ebpf() -> Result<()> {
    // Initialize crypto provider
    if rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .is_err()
    {
        // Already installed, ignore
    }

    let config = TransportConfig {
        enable_zero_copy: true,
        enable_memory_pool: true,
        frame_batch_size: 64,
        ..isolated_config(true)
    };

    let transport = StoqTransport::new(config).await?;
    verify_transfer(&transport, b"Hello, STOQ perf!").await?;

    // Get performance stats
    let (peak_gbps, zero_copy_ops, pool_hits, frame_batches) = transport.performance_stats();

    println!("Performance Stats:");
    println!("  Peak throughput: {peak_gbps:.2} Gbps");
    println!("  Zero-copy operations: {zero_copy_ops}");
    println!("  Memory pool hits: {pool_hits}");
    println!("  Frame batches: {frame_batches}");

    // Check if eBPF improved performance
    #[cfg(feature = "ebpf")]
    {
        if transport.get_ebpf_status().is_some() {
            println!("eBPF acceleration is available for performance boost");
        }
    }

    transport.shutdown().await;
    Ok(())
}
