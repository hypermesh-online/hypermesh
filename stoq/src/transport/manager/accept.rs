// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Letting callers in. Every caller's handshake runs by itself, so one that is
//! slow or never answers holds up nobody else.

use anyhow::{anyhow, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::task::JoinSet;
use tracing::{debug, info};

use super::homes::Place;
use super::{construction, StoqTransport};
use crate::transport::connection::{Connection, Endpoint};
use crate::transport::unread;

/// With this many handshakes under way, a new caller first has to show that it
/// receives what is sent to its address. Until it does, it costs no memory here.
const BUSY: usize = 16;

/// A caller whose handshake is complete.
pub(crate) struct Caller {
    connected: quinn::Connection,
    place: Place,
    lets_unread: u32,
}

/// Handshakes under way, started by [`StoqTransport::accept_next`].
pub(crate) type Handshakes = Arc<Mutex<JoinSet<Result<Caller>>>>;

fn accepted_endpoint(remote_addr: SocketAddr) -> Result<Endpoint> {
    let SocketAddr::V6(addr) = remote_addr else {
        return Err(anyhow!(
            "IPv4 connections are not supported - STOQ is IPv6-only"
        ));
    };
    Ok(Endpoint::new(*addr.ip(), remote_addr.port()))
}

/// Bytes that may be on their way to all peers together, sent and not acknowledged.
const ON_THEIR_WAY: usize = 128 * 1024 * 1024;

/// What each of so many connections may have of that. The most is enough for 300 Mbit/s over 100 ms.
fn send_window(connections: usize) -> u64 {
    let share = ON_THEIR_WAY / connections.max(1);
    share.clamp(256 * 1024, 4 * 1024 * 1024) as u64
}

impl StoqTransport {
    /// Accept an incoming connection, returning an error if the endpoint is closed.
    pub async fn accept(&self) -> Result<Arc<Connection>> {
        self.accept_next()
            .await?
            .ok_or_else(|| anyhow!("No incoming connection"))
    }

    /// The next connection whose handshake is complete, or `None` when the endpoint
    /// is closed. A failed handshake is an error that concerns that caller only.
    pub async fn accept_next(&self) -> Result<Option<Arc<Connection>>> {
        let mut handshakes = self.handshakes.lock().await;
        loop {
            tokio::select! {
                incoming = self.endpoint.accept() => match incoming {
                    Some(incoming) => self.start_handshake(incoming, &mut handshakes),
                    None => return Ok(None),
                },
                Some(done) = handshakes.join_next() => {
                    return self.accepted(done??).map(Some);
                }
            }
        }
    }

    fn start_handshake(&self, incoming: quinn::Incoming, handshakes: &mut JoinSet<Result<Caller>>) {
        let caller = incoming.remote_address();
        let limit = self.config.max_connections.map(|max| max as usize);
        if limit.is_some_and(|max| self.endpoint.open_connections() >= max) {
            debug!("Refusing {caller}: the limit of {limit:?} connections is reached");
            return incoming.refuse();
        }
        if handshakes.len() >= BUSY && incoming.may_retry() {
            // Fails only for a caller that has already been asked.
            let _ = incoming.retry();
            return;
        }
        let most = self.config.max_connections_per_home;
        let Some(place) = self.homes.enter(caller, most) else {
            debug!("Refusing {caller}: its home has {most} connections");
            return incoming.refuse();
        };
        let deadline = self.config.connection_timeout;
        let lets_unread = unread::beside(self.endpoint.open_connections());
        let settings = construction::quinn_transport(&self.config, lets_unread);
        let mut for_caller = self.for_callers.clone();
        handshakes.spawn(async move {
            for_caller.transport_config(Arc::new(settings?));
            let connecting = incoming.accept_with(Arc::new(for_caller))?;
            let connected = tokio::time::timeout(deadline, connecting).await;
            let late = |_| anyhow!("{caller} did not complete the handshake in time");
            Ok(Caller {
                connected: connected.map_err(late)??,
                place,
                lets_unread,
            })
        });
    }

    fn accepted(&self, caller: Caller) -> Result<Arc<Connection>> {
        let (place, lets_unread) = (caller.place, caller.lets_unread);
        let connected = caller.connected;
        let caller = connected.remote_address();
        let mut connection = Connection::new_optimized(
            connected,
            accepted_endpoint(caller)?,
            self.metrics.clone(),
            self.memory_pool.clone(),
            self.config.frame_batch_size,
            self.config.connection_idle_timeout,
        );
        connection.lets_unread = lets_unread;
        let connection = Arc::new(connection);
        self.keep_while_open(&connection, Some(place));
        info!("Accepted connection from {caller}");
        Ok(connection)
    }

    /// List a connection until it closes, whichever side closes it. A caller's
    /// place is kept as long.
    pub(super) fn keep_while_open(&self, connection: &Arc<Connection>, place: Option<Place>) {
        let (id, open) = (connection.id(), connection.inner.clone());
        self.connections.insert(id.clone(), connection.clone());
        open.set_send_window(send_window(self.connections.len()));
        self.metrics.record_connection_established();
        let connections = self.connections.clone();
        let adaptive = self.adaptive_connections.clone();
        let (manager, metrics) = (self.adaptation_manager.clone(), self.metrics.clone());
        tokio::spawn(async move {
            open.closed().await;
            // `open` lives until the end, so no other connection has this id yet.
            connections.remove(&id);
            adaptive.remove(&id);
            manager.unregister_connection(&id);
            metrics.record_connection_closed();
            drop(place);
        });
    }
}
