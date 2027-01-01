# What we test, and what came out

HyperMesh 0.2.0-beta.1, 31 December 2026. **There is no release yet.** The build we had meant for it failed on 31 December: with many programs storing at once, a node stood still for good. That is repaired, and since then we test nodes under load ([what that found](#under-load)). The numbers of the gate are those of the repaired branch; speed, website and guides were tested on the build before. We ran these tests ourselves: **nobody outside the project has audited it.**

| Area | The question | Result | Not tested yet |
|---|---|---|---|
| [Completeness](#completeness) | Does it do what we say it is? | 6 of 8 rules hold | The two that do not hold |
| [Security](#security) | What can a stranger do to a node? | 206 of 206 checks | An attack by somebody independent |
| [Access](#access) | Does only the right person get in? | 354 of 354 checks | Several users on one node |
| [Reliability](#reliability) | Is anything lost when machines fail, or with time? | 270 of 270 checks. The 24-hour run has to be done again | Weeks, and hundreds of real people |
| [Speed](#speed) | How fast is it, and what does it need? | Measured below | ARM hardware; many files at once |
| [Accessibility](#accessibility) | Can everybody read the website? | No fault left that a program can find | A screen reader, used by a person |
| [Ease of use](#ease-of-use) | Does a stranger get through the guide? | Yes, but 4 things would have stopped or misled one. Repaired | People. The tester was a program |
| [Integration](#integration) | Can a developer build on it from the documents alone? | Yes, but 2 things were dangerous. Repaired | The C library from other languages than Python; a real bank |
| [Compliance](#compliance) | Licences, known holes, personal data | See below | Any certification |

## Completeness

Eight rules say what HyperMesh is; the [README](../README.md#what-it-is) shows them. A rule holds only if programs that do what a user does show it, on every change. [`tests/e2e/run.sh`](../tests/e2e/run.sh) starts real nodes as separate programs, in 46 scenarios, in a private and in a public network: 1,848 of 1,848 checks. An unoptimised build passes them on two processor cores as well, and on GitHub on every change.

| Checks | About |
|---|---|
| 579 | Files, names, types, messages, links between nodes, packages, payments, the SDK, the C library |
| 360 | Who may read, write and store; a node that changes its key |
| 324 | Nodes that crash, leave, or come back; a very slow line, and one that loses packets |
| 208 | Joining: the gateway, browsers, homes behind a router, crowds, a node linked only to a public one |
| 238 | Strangers who send nonsense, too much, or nothing, or stop halfway; damaged and odd input, different on every run |
| 96 | What people get wrong, the codes of the refusals, and a node that has no more room |

Rules 7 and 8 do not hold: a network has no first block that a joining node adopts, and the kernel does not check traffic.

## Security

- **Strangers and hostile peers.** A peer that proves who it is and then sends nonsense, one that sends more than its share, callers that never finish, old encryption, too many requests: the node goes on serving the others.
- **What a break-in would reach.** On Linux with kernel 6.2 or later a node gives up what it does not need when it starts: it reads none of your files, writes only in its own folder, and starts no program but the one you name for payments ([more](guides/INSTALL.md#what-the-node-may-do-on-your-machine)). Each scenario checks that it did. Installed as services, node and gateway run as different users. Nobody outside the project has tried to break out of it.
- **Installing and updating.** On a machine of its own, the installer refuses what nobody or somebody else signed, an archive that was changed, and an older release. If a new release does not run, the old one is put back: 28 checks. A bare Debian machine makes itself a public node with nobody logging in: 17 checks.
- **The public node, from outside.** Of all TCP ports, SSH (keys only) and HTTPS answer. HTTPS takes TLS 1.2 and 1.3 with modern ciphers only, and prefers a post-quantum key exchange.
- **Dependencies.** No known hole that the shipped programs reach. We pass over 19 advisories, each with its reason in [`.cargo/audit.toml`](../.cargo/audit.toml).
- **Known weakness.** One node id cannot fill more than an eighth of what a node keeps for others, about 1,200 files, but somebody with eight identities still can fill all of it.

Please [break it](guides/BREAK_IT.md).

## Access

A key opens an asset for whom the owner named, for as long as the owner said, and not after it is revoked. A node without permission is refused the content, the next version, and the knowledge that the asset exists. Scenario `unseen` looks for its id in every list, file and log of three other nodes that keep its pieces. What such a keeper does see: sealed pieces, their size rounded up, when they came and from which node, and who gets them when the owner is away. With `--scope device` no piece leaves your machine. A certificate for an asset comes from its owner only. On the machine itself, only root and the user who runs the node can speak to it or read its folder.

What cannot be taken back: a copy somebody made while they were allowed to read. The end of a key they already hold is kept by their own program, so somebody who changes that program can keep the key.

## Reliability

Nodes are stopped, killed in the middle of writing, cut off, and taken away for good. In these tests no stored file was lost, and missing pieces were made again while the owner was there. 120 newcomers joined one node at once; each found the files of all.

The long run: three nodes in three virtual machines store, share and fetch for 24.5 hours, and one of two is stopped or killed every hour. Two earlier builds ran it to the end, with all 1,542 checks passed. The build now has not run it yet.

### Under load

Since 31 December one scenario lets 24 hands at four nodes store, fetch, share, write and ask at once, while nodes are killed, stopped, frozen and cut off, packets get lost, and a disk is full. Afterwards everything that a node said was done has to be so. Outside the gate it also ran with 24 nodes around one public node. What that and more tests under load found, all repaired:

| Found | Now |
|---|---|
| Several programs storing at once could stop a node for good | It goes on |
| **60 peers that stopped halfway, in what they asked for or sent, brought a node from 270 to 1,600 MB.** A public node is ended at 1,200 | 40 to 150 MB more. Who does not go on for ten seconds is let go. One home gets a quarter of the room at most, and a node with many links lets each send less ahead. With 950 such peers from ten homes: 640 MB at most |
| Beside such peers `store` took 45 s, and hardly a piece of the file reached anybody | Not measurable. Who left something unanswered is asked last |
| On a slow line, or one that loses 5 packets in 100, `store` placed no piece at all with others, though `fetch` worked | It places them all, as fast as the line lets it: 600 KB in 23 s at 40 KB a second |
| **A line that loses one packet in 100 was used for a tenth of what it carries.** Every loss was taken for a full line, though we had set another method: that setting had never reached the transport | The setting holds, and a few losses are let pass while nothing queues: 10 MB in 3 s, not 27. Beside it on the same line, an old node gets as much as beside another old one |
| A node that started before its machine's clock was set ran, but could link to nobody, and issued no certificate even after the clock was right | It does not start and says why; the service tries again every 5 s. With a clock 300 days wrong everything works but certificates, and the refusal says how far the clocks are apart |
| A node whose gateway was gone took 10 s to start | 3 s, if it knows its network |
| Who was linked only to the public node could not open files whose owner had other peers too: it knew of them, and found too few pieces | The public node passes the pieces on |
| The first `fetch` of anything waited 0.3 s for nothing | 1 to 3 ms on one machine |
| A node that could not write a file told others its path, and so the name of its user | They hear that there is no room, or that it failed |
| A full disk made the others send the same again every two seconds | It says once that it has no room |

## Speed

One file of random bytes, public. The two lines with a delay lie between virtual machines (31 December). "Fetch" is a node that had none of it. Seconds, for the whole command.

| Line | File | Store | Fetch |
|---|---|---|---|
| Same machine, 24 cores | 1 MB | 0.2 | 0.3 |
| | 10 MB | 0.5 | 0.4 |
| | 100 MB | 1.6 | 0.9 |
| | 300 MB | 4.0 | 2.2 |
| Good: 100 Mbit/s, 50 ms there and back | 1 MB | 1.0 | 0.4 |
| | 10 MB | 2.7 | 0.9 |
| | 50 MB | 8.8 | 3.8 |
| Poor: 20 Mbit/s, 100 ms, 1 packet in 100 lost | 1 MB | 1.6 | 0.9 |
| | 10 MB | 8.4 | 3.1 |

- Storing sends about one and a half times the file, because it can lose pieces. Fetching asks all who have some at once.
- **A line may lose up to about two packets in a hundred without getting slow.** Until 31 December one in a hundred was enough: 10 MB took 27 seconds to fetch. With three in a hundred lost, 6 MB took 20 seconds at 8 Mbit/s, with five in a hundred 38. When a line gets longer in the middle, by another route for example, it takes 15 to 30 seconds until this holds again.
- **It needs about four times the size of the file in memory:** 1.1 to 1.3 GB for 300 MB. A file can be up to about 335 MB.
- Small files: 5 to 9 a second, stored one after another, depending on what else the machine does.
- A node at rest takes about 30 MB. One with 120 others linked took 278 MB and no processor time.

## Accessibility

Every page of the website, light and dark, on a desktop and on a phone, against WCAG 2.2 level AA with axe-core. The first pass found over 2,000 places with too little contrast, eight pages wider than a phone, and a closed menu that the keyboard still reached. All are repaired, on the page of the public node too. The repaired website is live.

A program finds perhaps half of what is wrong. The rest takes people.

## Ease of use

An AI agent that knew nothing of the project got the guide [How to connect](guides/ONBOARDING.md) and two empty machines. It joined, stored a file and got it back, shared it, and wrote a message. It also made the mistakes that people make. What it found, and what we did:

| Found | Now |
|---|---|
| The guide said that `share revoke` ends access. The other person could still open the file until their key ran out | The guide says so |
| `destroy` left keys behind, and the next node could not sign for its assets | It deletes all of the node |
| A node that was restarted as the program advised was alone | It goes back to its network by itself |
| `hypermesh status` did not see the installed service, and `store` quietly made a second node | Commands find the service. None but `connect` makes a node |
| A second `config init` reset the settings | It refuses |
| Sharing with a mistyped name "succeeded" | It is refused |
| About a hundred lines of log at the start, and never "you are connected" | A few plain lines |

**Still open:** a stored file cannot be deleted. The list of files shows ids and no names. Most answers are JSON.

## Integration

Another agent, in the part of a developer from outside, got the documents and the programs. It built a shared to-do list with the Rust SDK, talked to a node from Python, and connected a pretend bank.

| Found | Now |
|---|---|
| **A misspelt field made private data public:** `"privcy": "private"` was stored in the clear, without a word | Every command refuses a field it does not know |
| **After about 1,200 files of one author, other nodes had no room to list more, and nobody was told** | `store` and `status` say so |
| After a crash a node could run without answering commands | It takes its socket back, or stops with an error |
| Publishing the same type twice failed, so the example worked once | The same type twice is one type |
| Guides: no word on how to change data, a wrong path, a payment example that did not run | Corrected |

**Still open:** most errors have the same number and differ only in their text. Two programs that change the same thing at once do not notice each other. There are no events, no list of who has access, and no way to delete.

## Compliance

- **Licences.** Every dependency has a licence from a short list ([`deny.toml`](../deny.toml)). HyperMesh itself is under the Business Source License 1.1, which is not an open-source licence.
- **Cryptography.** Key exchange by ML-KEM (FIPS 203) on the line and for sharing. Assets at rest still use Kyber-1024, the version before the standard, and signatures use FALCON-1024, whose standard (FIPS 206) is not final; nodes can change over to it ([how](PQKD.md#the-key-a-node-signs-with)). No module is certified.
- **Personal data.** The website has no counter of visitors. Its status page loads figures from GitHub, which then sees the visitor's address. The public node keeps its log, with the addresses of callers, for seven days.
- **Missing:** a privacy statement, a way to have one's data removed from the public node, a list of parts (SBOM) with each release, `security.txt`. We claim no certification.

## Do it yourself

```bash
tests/e2e/build.sh
tests/e2e/run.sh target/debug/hypermesh
```

The last line takes about a minute on a fast machine, needs no root, and touches no node you run. For the installer and a public node that makes itself, with podman and a packed release ([how](RELEASING.md#without-github)):

```bash
tests/e2e/installer.sh packed
tests/e2e/public_node.sh packed
```
