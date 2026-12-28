// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;

#[test]
fn test_brotli_compression() {
    let compressor = Compressor::default();
    let data = vec![0u8; 10000]; // Highly compressible data

    let (compressed, stats) = compressor
        .compress(&data)
        .expect("test: compression operation");
    assert!(compressed.len() < data.len());
    assert!(stats.ratio < 1.0);

    let decompressed = compressor
        .decompress(&compressed)
        .expect("test: compression operation");
    assert_eq!(decompressed, data);
}

#[test]
fn test_brotli_text_compression() {
    let config = CompressionConfig {
        algorithm: CompressionAlgorithm::Brotli,
        level: 4,
        ..Default::default()
    };
    let compressor = Compressor::new(config);
    let data = b"Hello, World! ".repeat(1000);

    let (compressed, stats) = compressor
        .compress(&data)
        .expect("test: compression operation");
    assert!(compressed.len() < data.len());
    assert!(stats.ratio < 0.1); // Brotli excels at text compression

    let decompressed = compressor
        .decompress(&compressed)
        .expect("test: compression operation");
    assert_eq!(decompressed, data);
}

#[test]
fn test_no_compression() {
    let config = CompressionConfig {
        algorithm: CompressionAlgorithm::None,
        ..Default::default()
    };
    let compressor = Compressor::new(config);
    let data = vec![1, 2, 3, 4, 5];

    let (compressed, stats) = compressor
        .compress(&data)
        .expect("test: compression operation");
    assert_eq!(compressed, data);
    assert_eq!(stats.ratio, 1.0);
}

#[test]
fn test_compression_stats() {
    let compressor = Compressor::default();
    let data = vec![0u8; 100000];

    let (_, stats) = compressor
        .compress(&data)
        .expect("test: compression operation");
    assert_eq!(stats.original_size, 100000);
    assert!(stats.compressed_size < stats.original_size);
    assert!(stats.ratio < 1.0);
    assert!(stats.throughput_mbps > 0.0);
}

#[test]
fn test_different_brotli_levels() {
    let data = b"The quick brown fox jumps over the lazy dog. ".repeat(1000);

    for level in [1, 4, 7, 11] {
        let config = CompressionConfig {
            algorithm: CompressionAlgorithm::Brotli,
            level,
            ..Default::default()
        };
        let compressor = Compressor::new(config);

        let (compressed, stats) = compressor
            .compress(&data)
            .expect("test: compression operation");
        let decompressed = compressor
            .decompress(&compressed)
            .expect("test: compression operation");
        assert_eq!(decompressed, data);
        assert!(stats.ratio < 1.0);

        // Higher levels should generally give better compression
        if level > 1 {
            println!(
                "Level {}: ratio = {:.3}, size = {}",
                level,
                stats.ratio,
                compressed.len()
            );
        }
    }
}

#[test]
fn test_streaming_compression() {
    let config = CompressionConfig {
        algorithm: CompressionAlgorithm::Brotli,
        level: 4,
        streaming: true,
        ..Default::default()
    };
    let compressor = Compressor::new(config);

    // Create large test data
    let data = b"Stream test data. ".repeat(10000);
    let mut reader = std::io::Cursor::new(&data);
    let mut output = Vec::new();

    let stats = compressor
        .compress_stream(&mut reader, &mut output)
        .expect("test: expected success");

    assert!(output.len() < data.len());
    assert!(stats.ratio < 1.0);

    // Verify we can decompress
    let decompressed = compressor
        .decompress(&output)
        .expect("test: compression operation");
    assert_eq!(decompressed, data);
}

// --- Zstd and Auto tests ---

#[test]
fn test_zstd_compression_roundtrip() {
    let data = b"Hello, zstd compression! This is a test of the zstd algorithm.".repeat(100);
    let compressor = Compressor::new(CompressionConfig {
        algorithm: CompressionAlgorithm::Zstd,
        level: 3,
        ..CompressionConfig::default()
    });
    let (compressed, stats) = compressor.compress(&data).expect("test: compress");
    assert!(compressed.len() < data.len(), "test: zstd should compress");
    assert!(stats.ratio < 1.0);

    let decompressed = compressor
        .decompress(&compressed)
        .expect("test: decompress");
    assert_eq!(decompressed, data);
}

#[test]
fn test_zstd_large_data() {
    let data: Vec<u8> = (0..1_000_000).map(|i| (i % 256) as u8).collect();
    let compressor = Compressor::new(CompressionConfig {
        algorithm: CompressionAlgorithm::Zstd,
        level: 3,
        ..CompressionConfig::default()
    });
    let (compressed, _) = compressor.compress(&data).expect("test: compress 1MB");
    let decompressed = compressor
        .decompress(&compressed)
        .expect("test: decompress 1MB");
    assert_eq!(decompressed, data);
}

#[test]
fn test_auto_detect_video_skips_compression() {
    let compressor = Compressor::default();
    assert!(matches!(
        compressor.select_algorithm("video/mp4", 1000),
        CompressionAlgorithm::None
    ));
    assert!(matches!(
        compressor.select_algorithm("audio/mpeg", 1000),
        CompressionAlgorithm::None
    ));
    assert!(matches!(
        compressor.select_algorithm("image/jpeg", 1000),
        CompressionAlgorithm::None
    ));
    assert!(matches!(
        compressor.select_algorithm("application/zip", 1000),
        CompressionAlgorithm::None
    ));
}

#[test]
fn test_auto_detect_text_uses_brotli() {
    let compressor = Compressor::default();
    assert!(matches!(
        compressor.select_algorithm("text/html", 5000),
        CompressionAlgorithm::Brotli
    ));
    assert!(matches!(
        compressor.select_algorithm("application/json", 1_000_000),
        CompressionAlgorithm::Brotli
    ));
}

#[test]
fn test_auto_detect_large_text_uses_zstd() {
    let compressor = Compressor::default();
    // Text > 10MB uses zstd
    assert!(matches!(
        compressor.select_algorithm("text/plain", 20_000_000),
        CompressionAlgorithm::Zstd
    ));
}

#[test]
fn test_auto_detect_binary_uses_zstd() {
    let compressor = Compressor::default();
    assert!(matches!(
        compressor.select_algorithm("application/octet-stream", 1000),
        CompressionAlgorithm::Zstd
    ));
    assert!(matches!(
        compressor.select_algorithm("application/pdf", 1000),
        CompressionAlgorithm::Zstd
    ));
}

#[test]
fn a_few_bytes_cannot_fill_the_memory() {
    for algorithm in [
        CompressionAlgorithm::Brotli,
        CompressionAlgorithm::Zstd,
        CompressionAlgorithm::Auto,
    ] {
        let compressor = Compressor::new(CompressionConfig {
            algorithm,
            ..CompressionConfig::default()
        });
        let zeros = vec![0; 10_000_000];
        let (small, _) = compressor.compress(&zeros).expect("test: compress");
        assert!(small.len() < 10_000);
        let whole = compressor.decompress_up_to(&small, zeros.len());
        assert_eq!(whole.expect("test: it fits").len(), zeros.len());
        let refused = compressor.decompress_up_to(&small, zeros.len() - 1);
        let refused = refused.expect_err("test: too large").to_string();
        assert!(refused.contains("more than 9999999 bytes"), "{refused}");
    }
}
