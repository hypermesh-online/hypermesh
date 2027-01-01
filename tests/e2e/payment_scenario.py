# Copyright 2026 Hypermesh Foundation. All rights reserved.
# Licensed under the Business Source License 1.1.
"""Payments: one node asks, the other pays through its owner's bank, and both know the price."""
import json
import pathlib
import shutil

from harness import check, wait

BANK = pathlib.Path(__file__).resolve().parent / "bank.py"


def bank_for(gate, node):
    """A pretend bank of the node's owner, and the node set to use it."""
    folder = node.home / "bank"
    folder.mkdir()
    (node.home / "ledger").symlink_to(gate.work / "ledger")
    program = folder / "bank.py"
    shutil.copy(BANK, program)
    said = [node.cli("config", "set", "payments.provider", str(program)),
            node.cli("config", "set", "payments.account", f"IBAN-{node.name}")]
    check(f"{node.name}'s owner names a bank", all("Set payments" in s for s in said), said[-1].strip()[-200:])
    return folder


def ask(node, payer, *options, amount="900 EUR", quantity="10 g", asset="gold"):
    return node.ask("caesar", "request", asset, f"--from={payer}", f"--amount={amount}", f"--quantity={quantity}", *options)


def is_eur(moved, value):
    amount = (moved or {}).get("amount", {})
    return amount.get("currency") == "EUR" and float(amount.get("value", 0)) == value


def state(node, ident):
    return node.ok("caesar.show", {"id": ident}).get("state")


def becomes(node, ident, wanted, secs=15):
    return wait(lambda: state(node, ident) == wanted, secs)


def error(node, method, params):
    return node.rpc(method, params).get("error", {}).get("message", "")


def times_asked(gate, ident):
    asked = gate.work / "ledger" / f"{ident}.asked"
    return len(asked.read_text()) if asked.exists() else 0


def linked(*nodes):
    return wait(lambda: all(n.peers() >= len(nodes) - 1 for n in nodes), 20)


def sandbox(a, b, ident_b):
    """Without a bank, a node only pretends, and says so."""
    seen = a.ok("caesar.overview").get("provider")
    check("a node without a bank has the sandbox", seen == {"name": "sandbox", "money": False}, seen)
    ident = ask(a, ident_b, asset="tea").get("id", "")
    check("a asks b for money", ident and becomes(b, ident, "open"), state(b, ident))
    paid = b.ask("caesar", "pay", ident)
    check("b pays, and both know it", paid.get("state") == "sent" and becomes(a, ident, "done") and becomes(b, ident, "done"), paid)
    markets = b.ok("caesar.prices", {"asset": "tea"}).get("markets") or [{}]
    check("the price is marked as no money", markets[0].get("money") is False and len(markets) == 1, markets)


def paid_once(gate, a, b, ident_b):
    """The amounts are what the two banks said, and a request is paid once."""
    ident = ask(a, ident_b, "--publish").get("id", "")
    check("a asks b for 900 EUR for 10 g of gold", ident and becomes(b, ident, "open"))
    paid = b.ask("caesar", "pay", ident[:10])
    check("b's bank sends it, with a fee", is_eur(paid.get("sent"), 902.5), paid.get("sent"))
    done = becomes(a, ident, "done") and becomes(b, ident, "done")
    came = b.ok("caesar.show", {"id": ident}).get("received")
    check("a's bank receives it, and b hears that", done and is_eur(came, 900), came)
    again = error(b, "caesar.pay", {"id": ident})
    check("a second payment is refused", "it is paid" in again and times_asked(gate, ident) == 1, again)
    late = error(b, "caesar.cancel", {"id": ident})
    check("and so is cancelling it", "it is paid" in late, late)
    return ident


def refusals(gate, a, b, bank_b, ident_a, ident_b):
    """What is not paid, and why."""
    bad = [("not above zero", {"amount": "-5 EUR"}), ("not a number and a currency", {"amount": "5"}), ("not above zero", {"quantity": "0 g"}),
           ("name for goods", {"asset": "Gold Bars"}), ("from one node to another", {"payer": ident_a})]
    said = [str(ask(a, w.pop("payer", ident_b), **w).get("message", "")) for _, w in bad]
    check("nonsense is refused", all(why in s for (why, _), s in zip(bad, said)), said)

    ident = ask(a, ident_b).get("id", "")
    becomes(b, ident, "open")
    (bank_b / "refuse").write_text("not enough in the account")
    said = error(b, "caesar.pay", {"id": ident})
    check("b learns why its bank refuses", "not enough in the account" in said, said)
    check("the request stays open", state(b, ident) == "open" and state(a, ident) == "open")
    (bank_b / "refuse").unlink()
    b.ok("caesar.cancel", {"id": ident})
    check("b declines it, and a hears that", becomes(a, ident, "cancelled"), state(a, ident))
    said = error(b, "caesar.pay", {"id": ident})
    check("then it cannot be paid", "it is cancelled" in said and times_asked(gate, ident) == 0, said)

    ident = ask(a, ident_b, "--valid", "0").get("message", "")
    check("a request without time to pay is refused", "90 days" in ident, ident)


def killed_while_paying(gate, a, b, bank_b, ident_b):
    """The node dies while its bank is at work. The money goes once, and both hear of it."""
    ident = ask(a, ident_b, "--publish", amount="450 EUR", quantity="5 g").get("id", "")
    becomes(b, ident, "open")
    (bank_b / "slow").write_text("3")
    b.host.popen(b.base + ["caesar", "pay", ident], b.env, b.home / "pay.log")
    asked = wait(lambda: times_asked(gate, ident) == 1, 10, 0.1)
    b.kill()
    check("b dies while its bank pays", asked and not (gate.work / "ledger" / ident).exists())
    check("b starts again", b.start())
    said = error(b, "caesar.pay", {"id": ident})
    known = "it is being paid" in said or "it is paid" in said
    check("b does not pay again: it may have paid", known, said)
    check("b's bank tells it that it did", becomes(b, ident, "done", 40), b.ok("caesar.show", {"id": ident}))
    check("the money went once", becomes(a, ident, "done") and times_asked(gate, ident) == 1, times_asked(gate, ident))
    (bank_b / "slow").unlink()
    return ident


def apart(a, b, ident_b):
    """A statement waits for the other node."""
    b.stop()
    ident = ask(a, ident_b, amount="1 EUR", quantity="1 g", asset="tea").get("id", "")
    show = a.ok("caesar.show", {"id": ident})
    check("a request to a node that is away waits", show.get("told") is False and show.get("state") == "open", show)
    check("b hears of it when it is back", b.start() and becomes(b, ident, "open", 30), state(b, ident))
    b.ok("caesar.pay", {"id": ident})
    a.stop()
    check("both have it after a is back", a.start() and becomes(b, ident, "done", 40) and state(a, ident) == "done")


def payment(gate):
    (gate.work / "ledger").mkdir()
    a, b, up = gate.pair()
    if not up:
        return
    ident_a, ident_b = a.ok("status")["node_id"], b.ok("status")["node_id"]
    sandbox(a, b, ident_b)

    bank_for(gate, a)
    ident = ask(a, ident_b, asset="tea").get("id", "")
    becomes(b, ident, "open")
    bank_b = bank_for(gate, b)
    b.stop(), a.stop()
    check("b restarts with its bank", a.start() and b.start() and linked(a, b))
    said = error(b, "caesar.pay", {"id": ident})
    check("a bank does not answer for a sandbox", "do not go together" in said, said)

    first = paid_once(gate, a, b, ident_b)
    refusals(gate, a, b, bank_b, ident_a, ident_b)
    second = killed_while_paying(gate, a, b, bank_b, ident_b)
    apart(a, b, ident_b)

    c = gate.node("c", ["a", "b"])
    check("c joins, which had no part in this", c.start() and linked(a, b, c))
    trades = lambda: c.ok("caesar.prices", {"asset": "gold"}).get("trades", [])  # noqa: E731
    seen = wait(lambda: len(trades()) == 2 and trades(), 30) or trades()
    check("c sees both published prices, once each", {t["exchange"] for t in seen} == {first, second}, seen)
    markets = c.ok("caesar.prices", {"asset": "gold"}).get("markets") or [{}]
    market = markets[0]
    good = market.get("money") is True and market.get("currency") == "EUR" and 90 < float(market.get("typical", 0)) < 90.3
    check("and what a gram of gold goes for", good, markets)
    check("but not a price nobody published", not c.ok("caesar.prices", {"asset": "tea"}).get("trades"))
    check("nor the requests of others", c.ok("caesar.list").get("count") == 0)
    listed = json.dumps(c.ok("asset.list"))
    check("which it is not told of either", ident not in listed and first not in listed)
    data = b"".join(path.read_bytes() for path in (c.home / "data").rglob("*") if path.is_file())
    check("a price does not name the account", first.encode() in data and b"IBAN-" not in data, f"{len(data)} bytes looked through")
