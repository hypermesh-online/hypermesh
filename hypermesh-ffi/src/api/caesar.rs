// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

//! Payments between nodes, and the prices they show: the daemon's `caesar.*` methods.

use crate::error_state;
use crate::handle::{borrow_handle, HypermeshClientHandle};
use crate::{json_to_cstring, ptr_to_str};
use serde_json::{json, Value};
use std::os::raw::c_char;

/// Call `method`. The reply as JSON, or NULL with the error set.
unsafe fn call(client: *mut HypermeshClientHandle, method: &str, params: Value) -> *mut c_char {
    let Some(h) = borrow_handle(client) else {
        return std::ptr::null_mut();
    };
    match h.runtime.block_on(h.client.raw_call(method, params)) {
        Ok(reply) => json_to_cstring(&reply),
        Err(e) => {
            error_state::set_last_error(e.to_string());
            std::ptr::null_mut()
        }
    }
}

unsafe fn call_with_id(
    client: *mut HypermeshClientHandle,
    method: &str,
    id: *const c_char,
) -> *mut c_char {
    match ptr_to_str(id, "id") {
        Some(id) => call(client, method, json!({ "id": id })),
        None => std::ptr::null_mut(),
    }
}

/// Through whom the node pays, and what waits to be paid. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_caesar_overview(
    client: *mut HypermeshClientHandle,
) -> *mut c_char {
    call(client, "caesar.overview", json!({}))
}

/// Ask the node `from` to pay. Returns the request as JSON; its `id` names it from then on.
///
/// `asset` is what it gets, by the name its prices are kept under. `quantity` is like "10 g",
/// `amount` like "900 EUR". With `publish` everybody may see the price once it is paid.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// The strings must be valid null-terminated UTF-8.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_caesar_request(
    client: *mut HypermeshClientHandle,
    from: *const c_char,
    asset: *const c_char,
    quantity: *const c_char,
    amount: *const c_char,
    publish: bool,
) -> *mut c_char {
    let (Some(from), Some(asset), Some(quantity), Some(amount)) = (
        ptr_to_str(from, "from"),
        ptr_to_str(asset, "asset"),
        ptr_to_str(quantity, "quantity"),
        ptr_to_str(amount, "amount"),
    ) else {
        return std::ptr::null_mut();
    };
    let params = json!({
        "from": from, "asset": asset, "quantity": quantity, "amount": amount, "publish": publish,
    });
    call(client, "caesar.request", params)
}

/// Pay the request `id` through the node's payment provider. Returns JSON.
///
/// NULL does not mean that nothing was paid: ask `hypermesh_caesar_show`.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `id` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_caesar_pay(
    client: *mut HypermeshClientHandle,
    id: *const c_char,
) -> *mut c_char {
    call_with_id(client, "caesar.pay", id)
}

/// Withdraw a request of this node, or decline one of another. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `id` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_caesar_cancel(
    client: *mut HypermeshClientHandle,
    id: *const c_char,
) -> *mut c_char {
    call_with_id(client, "caesar.cancel", id)
}

/// The node's requests and payments, the newest first. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_caesar_list(client: *mut HypermeshClientHandle) -> *mut c_char {
    call(client, "caesar.list", json!({}))
}

/// One request, and what became of it. Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `id` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_caesar_show(
    client: *mut HypermeshClientHandle,
    id: *const c_char,
) -> *mut c_char {
    call_with_id(client, "caesar.show", id)
}

/// What `asset` goes for, and the latest `limit` trades that say so (0: 20). Returns JSON.
///
/// # Safety
///
/// `client` must be a valid pointer returned by `hypermesh_connect`.
/// `asset` must be a valid null-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn hypermesh_caesar_prices(
    client: *mut HypermeshClientHandle,
    asset: *const c_char,
    limit: u32,
) -> *mut c_char {
    let Some(asset) = ptr_to_str(asset, "asset") else {
        return std::ptr::null_mut();
    };
    let limit = Some(limit).filter(|limit| *limit > 0);
    call(
        client,
        "caesar.prices",
        json!({ "asset": asset, "limit": limit }),
    )
}
