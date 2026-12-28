// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! DNS subcommand handlers.

use anyhow::{Context, Result};
use tracing::info;

use blockmatrix::bootstrap::NodeBootstrap;
use blockmatrix::dns::local_names::LocalNames;
use blockmatrix::StateProof;

use crate::cli::DnsAction;
use trustchain::proof_of_state::StateProofOps;

/// Scan the blockchain for DNS-typed block entries and register them
/// in the local resolver.
pub async fn extract_dns_from_blockchain(
    dns: &blockmatrix::bootstrap::DnsResolver,
    bootstrap: &NodeBootstrap,
) {
    let chain = bootstrap.blockchain().get_chain().await;
    let mut count = 0u64;

    for block in &chain {
        let entries = blockmatrix::dns::extract_dns_entries_from_block(block);
        for (domain_name, ip_addr) in entries {
            dns.register(domain_name, ip_addr).await;
            count += 1;
        }
    }

    if count > 0 {
        info!("Extracted {count} DNS record(s) from blockchain");
    }
}

/// Run the Dns subcommand: register, resolve, or list DNS names.
pub async fn run_dns(
    action: DnsAction,
    bootstrap: &NodeBootstrap,
    data_dir: &std::path::Path,
    node_id: &str,
) -> Result<()> {
    match action {
        DnsAction::Register { name, addr, asset } => {
            let target_addr: std::net::IpAddr = if let Some(ref a) = addr {
                a.parse()
                    .with_context(|| format!("invalid IPv6 address: {a}"))?
            } else {
                std::net::IpAddr::from(std::net::Ipv6Addr::LOCALHOST)
            };

            let bc = bootstrap.blockchain();
            let state_proof = StateProof::generate_from_network(node_id)
                .await
                .context("PoS proof generation failed for DNS registration")?;
            let block = LocalNames::new(bootstrap.dns(), data_dir, node_id)
                .register(&bc, &state_proof, &name, target_addr, asset.as_deref())
                .await?;

            info!(
                "DNS block #{} stored locally (propagation deferred to next node start)",
                block.index,
            );

            println!();
            println!("  DNS Registered");
            println!("  --------------");
            println!("  name:  {name}");
            println!("  addr:  {target_addr}");
            println!("  block: {}", block.hash);
            println!("  chain: height {}", bc.get_height().await);
            println!();
        }
        DnsAction::Resolve { name, .. } => match bootstrap.dns().resolve(&name).await {
            Some(addr) => println!("{name} -> {addr}"),
            None => println!("{name}: not found"),
        },
        DnsAction::List => {
            let records = bootstrap.dns().all_records().await;
            if records.is_empty() {
                println!("No DNS records registered.");
            } else {
                println!();
                println!("  DNS Records");
                println!("  -----------");
                let mut sorted: Vec<_> = records.into_iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(&b.0));
                for (name, addr) in sorted {
                    println!("  {name:<20} -> {addr}");
                }
                println!();
            }
        }
    }
    Ok(())
}
