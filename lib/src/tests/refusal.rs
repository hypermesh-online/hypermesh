// Copyright 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.

use super::*;
use anyhow::{anyhow, Context};

#[test]
fn the_reason_stays_whatever_is_said_around_it() {
    let gone: anyhow::Result<()> = Err(Why::NotReachable.says("bob is not connected"));
    let said = gone.context("message not delivered").unwrap_err();
    assert_eq!(Why::of(&said), Some(Why::NotReachable));
    assert_eq!(
        format!("{said:#}"),
        "message not delivered: bob is not connected"
    );
    assert_eq!(Why::of(&anyhow!("the disk is broken")), None);
}

#[test]
fn a_code_stands_for_one_reason() {
    for why in [Why::Invalid, Why::NotFound, Why::Refused, Why::NotReachable] {
        assert_eq!(Why::from_code(why.code()), Some(why));
    }
    assert_eq!(Why::from_code(-32603), None);
}
