use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proxy {
    Default,
    None,
}

pub fn agent(seconds: u64, proxy: Proxy) -> ureq::Agent {
    let builder = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(seconds)));
    let builder = match proxy {
        Proxy::Default => builder,
        Proxy::None => builder.proxy(None),
    };
    builder.build().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    fn serve_once(response: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(response.as_bytes());
        });
        format!("http://{addr}")
    }

    #[test]
    fn redirects_and_error_statuses_are_returned_without_error() {
        for proxy in [Proxy::Default, Proxy::None] {
            let redirect_url =
                serve_once("HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\n\r\n");
            let response = agent(2, proxy).get(&redirect_url).call().unwrap();
            assert_eq!(response.status().as_u16(), 302);

            let error_url =
                serve_once("HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n");
            let response = agent(2, proxy).get(&error_url).call().unwrap();
            assert_eq!(response.status().as_u16(), 500);
        }
    }

    #[test]
    fn timeout_and_proxy_configuration_match_arguments() {
        let default_agent = agent(8, Proxy::Default);
        assert_eq!(default_agent.config().max_redirects(), 0);
        assert!(!default_agent.config().http_status_as_error());
        assert_eq!(
            default_agent.config().timeouts().global,
            Some(Duration::from_secs(8))
        );

        let direct_agent = agent(3, Proxy::None);
        assert_eq!(direct_agent.config().max_redirects(), 0);
        assert!(!direct_agent.config().http_status_as_error());
        assert_eq!(
            direct_agent.config().timeouts().global,
            Some(Duration::from_secs(3))
        );
        assert!(direct_agent.config().proxy().is_none());
    }
}
