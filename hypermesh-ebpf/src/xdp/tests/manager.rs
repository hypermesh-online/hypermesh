// Copyright (C) 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

use super::*;
#[test]
fn test_required_attach_maps_and_detach_isolation() {
    let mut m = XdpManager::new(PolicyManager::new().expect("pm")).expect("m");
    let (g, miss) = (XdpAttachMode::Generic, std::path::Path::new("/no.o"));
    let non_elf = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(m.attach_with_object_required("lo", g, miss).is_err());
    assert!(m.attach_with_object_required("no_if", g, &non_elf).is_err());
    assert!(m.attach_with_object_required("lo", g, &non_elf).is_err());
    assert!(m.kernel_attachment().is_none() && m.read_kernel_stats().is_err());
    assert!(m.read_connection_map_packets(9292).is_err());
    let mut att = XdpKernelAttachment::default();
    att.interface.push('a');
    *m.kernel_attachment.write() = Some(att.clone());
    m.attached.write().insert("a".into(), Default::default());
    m.attached.write().insert("b".into(), Default::default());
    assert!(m.detach("b").is_ok() && m.has_attachments());
    let k = cfg!(feature = "kernel-attach");
    let exp = if k { "already" } else { "kernel-attach" };
    let e = m.attach_with_object_required("c", g, miss).expect_err("g");
    assert!(e.to_string().contains(exp) && m.kernel_attachment() == Some(att));
    assert!(m.detach("a").is_ok() && m.kernel_attachment().is_none() && !m.has_attachments());
}
