#!/usr/bin/env python3
# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""A pretend bank: a payment program (`caesar-sdk/src/program.rs`) for the gate. It moves nothing.

It lies beside `ledger`, a folder both nodes' banks share: one file for each payment that was made,
and one for each time somebody asked for it. A file `slow` holds how many seconds a transfer takes,
a file `refuse` why there is none.
"""
import datetime
import json
import pathlib
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
LEDGER = HERE.parent / "ledger"
FEE = "2.50"


def moved(value, currency, reference):
    now = datetime.datetime.now(datetime.timezone.utc).isoformat()
    return {"moved": {"amount": {"value": value, "currency": currency}, "reference": reference, "at": now}}


def pay(payment):
    if (HERE / "refuse").exists():
        return {"refused": (HERE / "refuse").read_text()}
    made = LEDGER / payment["key"]
    with open(LEDGER / f"{payment['key']}.asked", "a") as asked:
        asked.write("x")
    if (HERE / "slow").exists():
        time.sleep(float((HERE / "slow").read_text()))
    if not made.exists():
        cents = round(float(payment["amount"]["value"]) * 100) + round(float(FEE) * 100)
        made.write_text(json.dumps(moved(f"{cents / 100:.2f}", payment["amount"]["currency"], f"T-{payment['key'][:8]}")))
    return json.loads(made.read_text())


def answer(question):
    if question == "describe":
        return {"name": "Pretend Bank", "money": True}
    asked = json.load(sys.stdin)
    payment = asked["payment"]
    made = LEDGER / payment["key"]
    if question == "pay":
        return pay(payment)
    if not made.exists():
        return {"moved": None}
    if question == "paid":
        return json.loads(made.read_text())
    return moved(payment["amount"]["value"], payment["amount"]["currency"], f"R-{payment['key'][:8]}")


print(json.dumps(answer(sys.argv[1])))
