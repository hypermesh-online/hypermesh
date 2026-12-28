// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Certificates for assets, and names, from the daemon.

use crate::error_state;
use crate::handle::{borrow_handle, HypermeshClientHandle};
use crate::{json_to_cstring, ptr_to_str};
use std::os::raw::c_char;

/// The certificates this node issued and those it holds. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_trustchain_certificates(
    client: *mut HypermeshClientHandle,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    match h
        .runtime
        .block_on(h.client.raw_call("trustchain.certs", serde_json::json!({})))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Get a certificate for an asset from its owner. Returns JSON.
///
/// `owner` is the owner's node ID; if it is empty, the node looks it up.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `asset_id` and `owner` must be valid null-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_trustchain_issue(
    client: *mut HypermeshClientHandle,
    asset_id: *const c_char,
    owner: *const c_char,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    let asset_str = match ptr_to_str(asset_id, "asset_id") {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };
    let owner_str = match ptr_to_str(owner, "owner") {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };
    let owner = Some(owner_str).filter(|owner| !owner.is_empty());
    let params = serde_json::json!({"asset_id": asset_str, "owner": owner});
    match h
        .runtime
        .block_on(h.client.raw_call("trustchain.issue", params))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Ask the issuer of a certificate (PEM) whether it stands. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `cert_pem` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_trustchain_validate(
    client: *mut HypermeshClientHandle,
    cert_pem: *const c_char,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    let pem_str = match ptr_to_str(cert_pem, "cert_pem") {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };
    let params = serde_json::json!({"certificate": pem_str});
    match h
        .runtime
        .block_on(h.client.raw_call("trustchain.validate", params))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Revoke a certificate this node issued, by its serial number. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `cert_id` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_trustchain_revoke(
    client: *mut HypermeshClientHandle,
    cert_id: *const c_char,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    let id_str = match ptr_to_str(cert_id, "cert_id") {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };
    let params = serde_json::json!({"serial": id_str});
    match h
        .runtime
        .block_on(h.client.raw_call("trustchain.revoke", params))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// The names registered on this node. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_trustchain_dns_zones(
    client: *mut HypermeshClientHandle,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    match h
        .runtime
        .block_on(h.client.raw_call("dns.list", serde_json::json!({})))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}
