# HyperMesh Go SDK

Go client for the HyperMesh node HTTP REST API. The gateway in this repository (`gateway/src/router.rs`) serves HTTP/3 only and routes `/health`, the dashboard paths and the `/api/v1/{trustchain,blockmatrix,hypermesh,stoq,caesar,catalog,ngauge}` prefixes; it registers no route for the node, blockchain, DNS, network, topology, asset, dashboard, config or domain paths this client requests (`/api/v1/status`, `/api/v1/ping`, `/api/v1/blockchain/...`, `/api/v1/dns/...` and the rest).

## Requirements

- Go 1.21+
- No Go module dependencies. With cgo enabled, `ffi.go` (`//go:build cgo`) is compiled too and links `-lhypermesh_ffi`; set `CGO_ENABLED=0` to build the HTTP client alone

## Install

```bash
go get github.com/hypermesh-online/sdk-go
```

## Usage

```go
package main

import (
    "context"
    "fmt"
    "log"

    hypermesh "github.com/hypermesh-online/sdk-go"
)

func main() {
    client := hypermesh.NewClient("https://localhost:8443")
    ctx := context.Background()

    // Node status
    status, err := client.Node.Status(ctx)
    if err != nil {
        log.Fatal(err)
    }
    fmt.Printf("Node %s is %s\n", status.NodeID, status.Status)

    // Blockchain height
    height, err := client.Blockchain.Height(ctx)
    if err != nil {
        log.Fatal(err)
    }
    fmt.Printf("Chain height: %d\n", height.Height)

    // DNS operations
    records, err := client.Dns.List(ctx)
    if err != nil {
        log.Fatal(err)
    }
    fmt.Printf("DNS records: %d\n", len(records.Records))

    err = client.Dns.Register(ctx, "my-service", "fd00::1")
    if err != nil {
        log.Fatal(err)
    }

    // Network peers
    peers, err := client.Network.Peers(ctx)
    if err != nil {
        log.Fatal(err)
    }
    fmt.Printf("Connected peers: %d\n", len(peers.Peers))

    // Domain management
    err = client.Domain.Register(ctx, "my-domain", "Public")
    if err != nil {
        log.Fatal(err)
    }

    err = client.Domain.Join(ctx, "other-domain", "invite-token")
    if err != nil {
        log.Fatal(err)
    }
}
```

## API Groups

| Group | Methods |
|-------|---------|
| `client.Node` | `Status`, `Ping` |
| `client.Blockchain` | `Height`, `Block`, `Validate` |
| `client.Dns` | `List`, `Resolve`, `Register` |
| `client.Network` | `Peers` |
| `client.Topology` | `Info`, `Neighbors` |
| `client.Asset` | `List` |
| `client.Dashboard` | `List`, `Info` |
| `client.Config` | `Show`, `Get` |
| `client.Domain` | `List`, `Register`, `Join` |

## Error Handling

All methods return `*HyperMeshError` for non-2xx HTTP responses:

```go
status, err := client.Node.Status(ctx)
if err != nil {
    var hmErr *hypermesh.HyperMeshError
    if errors.As(err, &hmErr) {
        fmt.Printf("API error: %d %s\n", hmErr.StatusCode, hmErr.Message)
        if hmErr.IsNotFound() {
            // handle 404
        }
    }
}
```

## Options

```go
// Custom timeout
client := hypermesh.NewClient("https://localhost:8443",
    hypermesh.WithTimeout(10 * time.Second),
)

// Custom http.Client
client := hypermesh.NewClient("https://localhost:8443",
    hypermesh.WithHTTPClient(&http.Client{
        Timeout: 5 * time.Second,
        Transport: &http.Transport{
            MaxIdleConns: 10,
        },
    }),
)
```
