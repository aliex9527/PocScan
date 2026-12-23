//! 公网出口地址查询。只在后台线程调用，允许阻塞。

use std::net::Ipv4Addr;
use std::time::Duration;

/// 依次尝试几个公共 IPv4 回显服务，返回第一个像公网地址的结果。
pub fn public_ipv4() -> Option<String> {
    const ENDPOINTS: [&str; 4] = [
        "https://checkip.amazonaws.com/",
        "https://ipv4.icanhazip.com/",
        "https://ifconfig.me/ip",
        "http://ip.3322.net/",
    ];

    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls);
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .max_redirects(3)
            // 4xx/5xx 不当作错误，交给下面的文本解析判断
            .http_status_as_error(false)
            .tls_config(tls.build())
            .build(),
    );

    for url in ENDPOINTS {
        let Ok(mut resp) = agent.get(url).call() else {
            continue;
        };
        let Ok(body) = resp.body_mut().with_config().limit(4096).read_to_string() else {
            continue;
        };
        if let Some(ip) = find_public_ipv4(&body) {
            return Some(ip);
        }
    }
    None
}

/// 从任意文本里挑出第一个像公网 IPv4 的片段。
fn find_public_ipv4(text: &str) -> Option<String> {
    for token in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let token = token.trim_matches('.');
        if token.split('.').count() != 4 {
            continue;
        }
        let Ok(ip) = token.parse::<Ipv4Addr>() else {
            continue;
        };
        if ip.is_private()
            || ip.is_loopback()
            || ip.is_link_local()
            || ip.is_broadcast()
            || ip.is_unspecified()
            || ip.is_multicast()
        {
            continue;
        }
        return Some(ip.to_string());
    }
    None
}
