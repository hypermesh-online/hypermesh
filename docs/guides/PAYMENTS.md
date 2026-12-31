# Payments and prices

One node asks another for money, the other pays through its owner's own bank, wallet or card
processor, and both sign what moved. Caesar holds nothing: no account, no coin, no key. What stays
is the price: what something cost the one and brought the other.

> Tested between nodes on one machine with a pretend bank (`tests/e2e/run.sh`, scenario `payment`), not yet between two machines and not with a real provider. There is no ready-made program for a bank or card processor yet.

## Ask and pay

```bash
# On the node that sells
hypermesh caesar request gold --quantity "10 g" --amount "900 EUR" --from <node-id> --publish

# On the node that buys
hypermesh caesar list
hypermesh caesar pay <id>
```

- `gold` is the name prices are kept under: small letters, digits and `. _ - / :`. An asset's id will do.
- `--publish` lets everybody see the price once it is paid. Whoever pays agrees to it by paying.
- A request can be paid for a day; `--valid <minutes>` changes that, up to 90 days.
- `caesar cancel <id>` withdraws a request, or declines another node's.
- A node that is away hears of it when it is back.

| State | |
|---|---|
| `open` | asked for, not paid |
| `paying` | this node's provider is at work, or has not said what became of it |
| `sent` | the payer's provider sent it; the payee's has not received it yet |
| `done` | both have signed what moved |
| `ended`, `cancelled` | it can no longer be paid |

A node never pays by itself, and never twice: if it stops while a payment is under way, it asks the
provider what became of it before it lets anybody pay again.

## Your provider

Without a setting a node uses the **sandbox**: it goes through all the steps, moves nothing, and
every record and price from it is marked `"money": false`. A sandbox and a real provider cannot meet.

```bash
hypermesh config set payments.provider /home/you/bin/my-bank
hypermesh config set payments.account "DE89 3704 0044 0532 0130 00"
```

Then restart the node. `payments.account` is where others pay you, and is part of every request.

The provider is a program of yours. The node runs it as `<program> <question>`, with JSON on its
standard input, and reads JSON from its standard output. It keeps the keys to your account; the node
never sees them. On Linux a small helper process runs it, `hypermesh teller`, because the node itself
[can start no program](INSTALL.md#what-the-node-may-do-on-your-machine). It runs your program and
nothing else.

Whoever breaks into your node could still have that program pay. Give it, or the account behind it, a
limit you can bear.

| Question | Input | Answer |
|---|---|---|
| `describe` | | `{"name": "My bank", "money": true}` |
| `pay` | `{"payment": …}` | `{"moved": …}` or `{"refused": "why"}` |
| `paid` | `{"payment": …}` | `{"moved": …}`, or `{"moved": null}` if it was never made |
| `received` | `{"payment": …, "sent": …}` | `{"moved": …}`, or `{"moved": null}` if nothing came yet |

- `payment` is `{"key", "amount": {"value": "900", "currency": "EUR"}, "account", "purpose"}`.
- `moved` and `sent` are `{"amount", "reference", "at"}`: what left the payer's account with fees, or
  what the payee's got; the provider's number for it; and when.
- **The same `key` is the same payment.** Asked to `pay` it again, the program answers what became of
  the first and pays nothing more. Most processors take such a key themselves.
- `refused` means that no money moved. If the program does not know, it ends with an error; so does
  one that takes longer than a minute. The node then asks `paid`.
- If two minutes after the start of a payment `paid` still says that it was never made, the request
  can be paid again.

A whole one, for a bank that does not exist. It moves nothing and writes a file for each payment, so
both nodes have to see the same folder: try it with [two nodes on one
machine](SDK.md#start-two-nodes-on-one-machine).

```python
#!/usr/bin/env python3
"""A pretend bank. It moves no money: it writes one file for each payment."""
import datetime
import json
import pathlib
import sys

BOOKS = pathlib.Path.home() / "pretend-bank"

question = sys.argv[1]
if question == "describe":
    print(json.dumps({"name": "Pretend bank", "money": False}))
    sys.exit()

payment = json.load(sys.stdin)["payment"]
entry = BOOKS / payment["key"]  # The same key is the same payment.

if question == "pay" and not entry.exists():
    BOOKS.mkdir(parents=True, exist_ok=True)
    now = datetime.datetime.now(datetime.timezone.utc).isoformat()
    reference = "T-" + payment["key"][:8]
    entry.write_text(json.dumps({"amount": payment["amount"], "reference": reference, "at": now}))

# `pay`, `paid` and `received` all ask what the books say.
print(json.dumps({"moved": json.loads(entry.read_text()) if entry.exists() else None}))
```

Make it executable with `chmod +x`.

## Prices

```bash
hypermesh caesar prices gold
```

shows for each unit and currency what one unit goes for (`typical`: the middle one of the latest
trades, one for each pair of nodes), and the trades themselves. A node counts its own trades and those
that connected nodes published. `caesar show` also says what an amount is in grams of gold, if the
node knows gold trades in that currency.

**A price says that two nodes signed it, not that the trade took place.** Two nodes of one owner can
write any price. Look at who traded before you rely on it.

Requests and payments stay on the two nodes. A published price shows everybody both nodes, the
asset, quantity, amounts, times, and the providers' names and numbers for the payment. The account
and the note stay with the two nodes: the price holds only a hash of them.

From a program: `caesar()` in the [Rust SDK](SDK.md), `hypermesh_caesar_*` in the C library.
