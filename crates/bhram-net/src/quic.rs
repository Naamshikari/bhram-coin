//! The default carrier: iroh (QUIC, hole punching, encrypted relays).
use crate::addr::{PeerAddr, PeerId};
use crate::link::{Knock, Later, Link, LinkError, Reader, Transport, Writer};
use crate::{NetError, Relays};
use iroh::endpoint::{
    presets, Connection, IdleTimeout, Incoming, IncomingAddr, QuicTransportConfig, VarInt,
};
use iroh::{Endpoint, RelayMode, RelayUrl, SecretKey, TransportAddr};
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

fn varint(n: u32) -> VarInt {
    VarInt::from_u32(n)
}
fn lost(e: impl std::fmt::Display) -> LinkError {
    LinkError(e.to_string())
}

fn settings() -> QuicTransportConfig {
    let mut b = QuicTransportConfig::builder()
        // Two message streams from the peer, a few questions at a time.
        .max_concurrent_uni_streams(varint(2))
        .max_concurrent_bidi_streams(varint(8))
        .stream_receive_window(varint(2 * 1024 * 1024))
        .receive_window(varint(4 * 1024 * 1024))
        .send_window(4 * 1024 * 1024)
        .datagram_receive_buffer_size(None)
        .keep_alive_interval(Duration::from_secs(4));
    if let Ok(t) = IdleTimeout::try_from(Duration::from_secs(15)) {
        b = b.max_idle_timeout(Some(t));
    }
    b.build()
}

pub struct Quic {
    pub endpoint: Endpoint,
    alpn: Vec<u8>,
    relays: Vec<RelayUrl>,
}

impl Quic {
    pub async fn bind(
        secret: &[u8; 32],
        alpn: Vec<u8>,
        listen: &[SocketAddr],
        relays: &Relays,
    ) -> Result<Self, NetError> {
        let mode = match relays {
            Relays::Off => RelayMode::Disabled,
            Relays::Public => RelayMode::Default,
            Relays::Custom(list) => RelayMode::custom(list.iter().cloned()),
        };
        let relays = mode.relay_map().urls();
        let mut b = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::from_bytes(secret))
            .alpns(vec![alpn.clone()])
            .relay_mode(mode)
            .transport_config(settings());
        if !listen.is_empty() {
            b = b.clear_ip_transports();
            for a in listen {
                b = b.bind_addr(*a).map_err(|e| NetError::Bind(e.to_string()))?;
            }
        }
        let endpoint = b.bind().await.map_err(|e| NetError::Bind(e.to_string()))?;
        Ok(Self {
            endpoint,
            alpn,
            relays,
        })
    }
}

impl Transport for Quic {
    fn name(&self) -> &'static str {
        "quic"
    }
    fn can_dial(&self, _: &PeerAddr) -> bool {
        // Even a bare key can be found on the local network.
        true
    }
    fn dial(&self, a: PeerAddr) -> Later<'_, Result<Arc<dyn Link>, LinkError>> {
        Box::pin(async move {
            let c = self
                .endpoint
                .connect(a.to_endpoint(), &self.alpn)
                .await
                .map_err(lost)?;
            Ok(Arc::new(c) as Arc<dyn Link>)
        })
    }
    fn next(&self) -> Later<'_, Option<Box<dyn Knock>>> {
        Box::pin(async {
            let i = self.endpoint.accept().await?;
            Some(Box::new(i) as Box<dyn Knock>)
        })
    }
    fn describe(&self, me: &mut PeerAddr) {
        let a = PeerAddr::from_endpoint(&self.endpoint.addr());
        me.ips = a.ips;
        me.relay = a.relay;
    }
    fn accepts_hint(&self, hint: &str) -> bool {
        RelayUrl::from_str(hint).is_ok_and(|r| self.relays.contains(&r))
    }
    fn wake(&self) -> Later<'_, ()> {
        Box::pin(self.endpoint.network_change())
    }
    fn shut(&self) -> Later<'_, ()> {
        Box::pin(self.endpoint.close())
    }
}

impl Link for Connection {
    fn peer(&self) -> PeerId {
        self.remote_id()
    }
    fn open(&self, urgent: bool) -> Later<'_, Result<Writer, LinkError>> {
        Box::pin(async move {
            let s = self.open_uni().await.map_err(lost)?;
            let _ = s.set_priority(i32::from(urgent));
            Ok(Box::new(s) as Writer)
        })
    }
    fn accept(&self) -> Later<'_, Result<Reader, LinkError>> {
        Box::pin(async { Ok(Box::new(self.accept_uni().await.map_err(lost)?) as Reader) })
    }
    fn ask(&self) -> Later<'_, Result<(Writer, Reader), LinkError>> {
        Box::pin(async {
            let (w, r) = self.open_bi().await.map_err(lost)?;
            Ok((Box::new(w) as Writer, Box::new(r) as Reader))
        })
    }
    fn asked(&self) -> Later<'_, Result<(Writer, Reader), LinkError>> {
        Box::pin(async {
            let (w, r) = self.accept_bi().await.map_err(lost)?;
            Ok((Box::new(w) as Writer, Box::new(r) as Reader))
        })
    }
    fn close(&self, code: u32, why: &'static [u8]) {
        Connection::close(self, varint(code), why);
    }
    fn closed(&self) -> Later<'_, ()> {
        Box::pin(async {
            Connection::closed(self).await;
        })
    }
    fn ip(&self) -> Option<SocketAddr> {
        let paths = self.paths();
        let used = paths.iter().find(|p| p.is_selected());
        match used.or_else(|| paths.iter().next())?.remote_addr() {
            TransportAddr::Ip(a) => Some(*a),
            _ => None,
        }
    }
    fn rtt(&self) -> Option<Duration> {
        let paths = self.paths();
        let used = paths.iter().find(|p| p.is_selected());
        used.map(|p| p.rtt())
    }
}

impl Knock for Incoming {
    fn ip(&self) -> Option<SocketAddr> {
        match self.remote_addr() {
            IncomingAddr::Ip(a) => Some(a),
            _ => None,
        }
    }
    fn ip_proven(&self) -> bool {
        self.remote_addr_validated()
    }
    fn prove_ip(self: Box<Self>) {
        let _ = self.retry();
    }
    fn ignore(self: Box<Self>) {
        Incoming::ignore(*self);
    }
    fn open(self: Box<Self>) -> Later<'static, Option<Arc<dyn Link>>> {
        Box::pin(async move {
            let c = Incoming::accept(*self).ok()?.await.ok()?;
            Some(Arc::new(c) as Arc<dyn Link>)
        })
    }
}
