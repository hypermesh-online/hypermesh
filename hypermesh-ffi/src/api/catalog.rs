// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Catalog registry FFI functions.
//!
//! All calls are forwarded to the blockmatrix daemon via JSON-RPC IPC
//! using `catalog.*` method names. The daemon relays to the Catalog service.

use crate::error_state;
use crate::handle::{borrow_handle, HypermeshClientHandle};
use crate::{json_to_cstring, ptr_to_str};
use std::os::raw::c_char;

/// The types this node knows, as JSON: up to 1,000 at once.
///
/// `query` keeps those whose name or description has it (NULL for all).
/// `page` is not used.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `query` must be a valid null-terminated UTF-8 string or NULL.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_catalog_browse(
    client: *mut HypermeshClientHandle,
    query: *const c_char,
    page: u32,
) -> *mut c_char {
    let _ = page;
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    let query = if query.is_null() {
        ""
    } else {
        match ptr_to_str(query, "query") {
            Some(s) => s,
            None => return std::ptr::null_mut(),
        }
    };
    let params = serde_json::json!({"query": query, "limit": 1000});
    match h
        .runtime
        .block_on(h.client.raw_call("catalog.search", params))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Search catalog packages by query string. Returns JSON array.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `query` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_catalog_search(
    client: *mut HypermeshClientHandle,
    query: *const c_char,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    let query_str = match ptr_to_str(query, "query") {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };
    let params = serde_json::json!({"query": query_str});
    match h
        .runtime
        .block_on(h.client.raw_call("catalog.search", params))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Every version of a package, as JSON. `name` is its name, or `name@<node id>` for another node's.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `name` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_catalog_package_info(
    client: *mut HypermeshClientHandle,
    name: *const c_char,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    let name_str = match ptr_to_str(name, "name") {
        Some(s) => s,
        None => return std::ptr::null_mut(),
    };
    let params = serde_json::json!({"package": name_str});
    match h
        .runtime
        .block_on(h.client.raw_call("package.info", params))
    {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Reserved: no node answers this yet, so it returns NULL with "method not found".
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_catalog_registry_stats(
    client: *mut HypermeshClientHandle,
) -> *mut c_char {
    let h = match borrow_handle(client) {
        Some(h) => h,
        None => return std::ptr::null_mut(),
    };
    match h.runtime.block_on(
        h.client
            .raw_call("catalog.registry_stats", serde_json::json!({})),
    ) {
        Ok(val) => json_to_cstring(&val),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}
