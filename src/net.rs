//! Every network request of the wallet goes through this module.
//!
//! Policy:
//! - A node or explorer on another machine is reached over HTTPS only: TLS 1.2 or 1.3 by rustls, certificates checked
//!   against the Mozilla root store (webpki-roots), host name checked. Plain HTTP is allowed for this machine (a node
//!   that the wallet started or that runs here) and, after a warning in the settings, for a private network address.
//! - No redirects, a connect timeout of 10 s, 30 s for a whole request, answers of at most 8 MiB, no cookies, no
//!   compression, a neutral User-Agent. An optional SOCKS5 proxy (Tor) resolves names on the proxy side.
//! - Nothing else is ever contacted: no update checks, no telemetry.

use std::net::IpAddr;
use std::time::Duration;

use serde_json::Value;

const MAX_ANSWER: u64 = 8 << 20;
/// The same for every copy and version, so that it tells a server nothing beyond "a wallet".
pub const USER_AGENT: &str = "neb-gui-wallet";

/// Where a URL points, which decides whether plain HTTP is acceptable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// This machine: 127.0.0.0/8, ::1 or `localhost`.
    Loopback,
    /// A private network: 10/8, 172.16/12, 192.168/16, 169.254/16, fc00::/7, fe80::/10.
    Private,
    Public,
}

/// A checked URL: scheme, host and optional port, with no path, query, user name or password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub https: bool,
    pub host: String,
    pub port: Option<u16>,
    pub reach: Reach,
}

impl Endpoint {
    pub fn base(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match self.port {
            Some(p) => format!("{scheme}://{host}:{p}"),
            None => format!("{scheme}://{host}"),
        }
    }
}

fn reach_of(host: &str) -> Reach {
    if host.eq_ignore_ascii_case("localhost") {
        return Reach::Loopback;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) if ip.is_loopback() => Reach::Loopback,
        Ok(IpAddr::V4(ip)) if ip.is_private() || ip.is_link_local() => Reach::Private,
        Ok(IpAddr::V6(ip)) if ip.is_loopback() => Reach::Loopback,
        Ok(IpAddr::V6(ip)) if (ip.segments()[0] & 0xfe00) == 0xfc00 || (ip.segments()[0] & 0xffc0) == 0xfe80 => {
            Reach::Private
        }
        _ => Reach::Public,
    }
}

/// Parses `https://host[:port]` or `http://host[:port]` (a trailing `/` is allowed). Plain HTTP to a public address is
/// refused; `allow_private_http` decides about a private network address.
pub fn parse_endpoint(text: &str, allow_private_http: bool) -> Result<Endpoint, String> {
    let text = text.trim();
    let (https, rest) = if let Some(r) = text.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = text.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("the address must start with https:// (or http:// for a node on this computer)".into());
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ', '\\']) {
        return Err("give only the scheme, the host and the port, e.g. https://node.example.org".into());
    }
    let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
        let (h, after) = v6.split_once(']').ok_or("bad IPv6 address")?;
        let port = match after.strip_prefix(':') {
            Some(p) => Some(p.parse::<u16>().map_err(|_| "bad port")?),
            None if after.is_empty() => None,
            None => return Err("bad address".into()),
        };
        (h.to_string(), port)
    } else {
        match rest.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p.parse::<u16>().map_err(|_| "bad port")?)),
            None => (rest.to_string(), None),
        }
    };
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
        return Err("bad host name".into());
    }
    let reach = reach_of(&host);
    if !https {
        match reach {
            Reach::Loopback => {}
            Reach::Private if allow_private_http => {}
            Reach::Private => return Err("plain http:// to another computer is not encrypted: allow it for your own network in the settings, or use https://".into()),
            Reach::Public => return Err("plain http:// is only allowed for a node on this computer: use https://".into()),
        }
    }
    Ok(Endpoint { https, host: host.to_lowercase(), port, reach })
}

/// Checks a proxy given as `host:port` or `socks5://host:port`; names are resolved by the proxy (socks5h).
pub fn parse_proxy(text: &str) -> Result<Option<String>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let rest = t.strip_prefix("socks5h://").or_else(|| t.strip_prefix("socks5://")).unwrap_or(t);
    let (host, port) = rest.rsplit_once(':').ok_or("proxy: give host:port, e.g. 127.0.0.1:9050")?;
    port.parse::<u16>().map_err(|_| "proxy: bad port")?;
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) {
        return Err("proxy: bad host".into());
    }
    Ok(Some(format!("socks5h://{host}:{port}")))
}

/// An HTTP client with the policy above. Cheap to clone.
#[derive(Clone)]
pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    /// `proxy` is the checked form from `parse_proxy`. The proxy applies to remote hosts only, never to this machine.
    pub fn new(proxy: Option<&str>, loopback: bool) -> Result<Http, String> {
        let mut config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(30)))
            .max_redirects(0)
            .save_redirect_history(false)
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .https_only(!loopback);
        // only the proxy of the settings: ureq would otherwise take one from ALL_PROXY / HTTPS_PROXY
        let proxy = match proxy {
            Some(p) if !loopback => Some(ureq::Proxy::new(p).map_err(|e| format!("proxy: {e}"))?),
            _ => None,
        };
        config = config.proxy(proxy);
        Ok(Http { agent: config.build().new_agent() })
    }

    fn read_body(mut response: ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, String> {
        response.body_mut().with_config().limit(MAX_ANSWER).read_to_vec().map_err(|e| e.to_string())
    }

    /// GET `url` and parse the answer as JSON; a status other than 200 is an error.
    pub fn get_json(&self, url: &str) -> Result<Value, String> {
        let response = self.agent.get(url).header("Accept", "application/json").call().map_err(|e| e.to_string())?;
        let status = response.status();
        let body = Self::read_body(response)?;
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        serde_json::from_slice(&body).map_err(|_| "the answer is not JSON".to_string())
    }

    /// A JSON-RPC call (spec/node.md section 7.2). A JSON-RPC error becomes `"message (code N)"`.
    pub fn rpc(&self, base: &str, method: &str, params: Vec<Value>) -> Result<Value, String> {
        let body = serde_json::json!({ "jsonrpc": "1.0", "id": 1, "method": method, "params": params }).to_string();
        let response = self
            .agent
            .post(format!("{base}/"))
            .header("Content-Type", "application/json")
            .send(body.as_bytes())
            .map_err(|e| e.to_string())?;
        let status = response.status();
        let body = Self::read_body(response)?;
        let value: Value = serde_json::from_slice(&body)
            .map_err(|_| if status == 200 { "the node did not answer JSON".to_string() } else { format!("HTTP {status}") })?;
        if let Some(error) = value.get("error")
            && !error.is_null()
        {
            let message = error.get("message").and_then(Value::as_str).unwrap_or("rpc error");
            let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
            return Err(format!("node says: {} (code {code})", sanitize(message)));
        }
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        value.get("result").cloned().ok_or_else(|| "the answer has no result".to_string())
    }
}

/// Text from a server, made safe to show: no control characters, no links, at most 160 characters.
pub fn sanitize(text: &str) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = clean
        .split_whitespace()
        .map(|w| if w.contains("://") || w.starts_with("www.") || (w.starts_with("neb1") && w.len() > 20) { "[…]" } else { w })
        .collect();
    let mut out: String = words.join(" ").chars().take(160).collect();
    if clean.chars().count() > 160 {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_text_is_tamed() {
        assert_eq!(sanitize("bad\ninput"), "bad input");
        assert_eq!(sanitize("update at https://evil.example now"), "update at […] now");
        assert_eq!(sanitize(&format!("send to neb1{}", "q".repeat(58))), "send to […]");
        assert_eq!(sanitize(&"x".repeat(300)).chars().count(), 161);
    }

    #[test]
    fn urls_follow_the_policy() {
        let e = parse_endpoint("https://rpc.neuralenginebyte.org", false).unwrap();
        assert_eq!((e.https, e.host.as_str(), e.port, e.reach), (true, "rpc.neuralenginebyte.org", None, Reach::Public));
        assert_eq!(e.base(), "https://rpc.neuralenginebyte.org");
        assert_eq!(parse_endpoint("http://127.0.0.1:8432/", false).unwrap().reach, Reach::Loopback);
        assert_eq!(parse_endpoint("http://localhost:8432", false).unwrap().port, Some(8432));
        assert_eq!(parse_endpoint("http://[::1]:8432", false).unwrap().base(), "http://[::1]:8432");
        assert!(parse_endpoint("http://node.example.org:8432", true).is_err());
        assert!(parse_endpoint("http://8.8.8.8:8432", true).is_err());
        assert!(parse_endpoint("http://192.168.1.5:8432", false).is_err());
        assert_eq!(parse_endpoint("http://192.168.1.5:8432", true).unwrap().reach, Reach::Private);
        assert!(parse_endpoint("https://user:pw@node.example.org", false).is_err());
        assert!(parse_endpoint("https://node.example.org/path", false).is_err());
        assert!(parse_endpoint("ftp://node.example.org", false).is_err());
        assert!(parse_endpoint("node.example.org", false).is_err());
    }

    #[test]
    fn proxies_resolve_names_remotely() {
        assert_eq!(parse_proxy("").unwrap(), None);
        assert_eq!(parse_proxy("127.0.0.1:9050").unwrap().unwrap(), "socks5h://127.0.0.1:9050");
        assert_eq!(parse_proxy("socks5://127.0.0.1:9150").unwrap().unwrap(), "socks5h://127.0.0.1:9150");
        assert!(parse_proxy("127.0.0.1").is_err());
    }
}
