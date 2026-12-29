//! A sign-in an application can present itself: it hands over the page's address instead of
//! printing it, can be cancelled at any point, and only accepts the answer meant for it.

use std::io;

use oauth2::{AuthorizationCode, CsrfToken, PkceCodeChallenge, PkceCodeVerifier, Scope};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{Duration, timeout},
};
use url::Url;

use crate::{OAuthClient, OAuthError, OAuthToken, get_socket_address};

/// How long a browser may take to send its request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_REQUEST_SIZE: usize = 16 * 1024;

/// A sign-in waiting for the user's browser. Dropping it stops listening.
pub struct Authorization {
    client: OAuthClient,
    listener: TcpListener,
    url: Url,
    state: CsrfToken,
    verifier: PkceCodeVerifier,
}

impl OAuthClient {
    /// Start listening at the redirect URI, which must be HTTP with a port.
    ///
    /// Send the user to [`Authorization::url`], then await [`Authorization::finish`].
    pub async fn begin(self) -> Result<Authorization, OAuthError> {
        let addr =
            get_socket_address(&self.redirect_uri).ok_or(OAuthError::AuthCodeListenerParse)?;
        let listener = TcpListener::bind(addr)
            .await
            .map_err(|e| OAuthError::AuthCodeListenerBind { addr, e })?;
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state) = self
            .client
            .authorize_url(CsrfToken::new_random)
            .add_scopes(self.scopes.iter().cloned().map(Scope::new))
            .set_pkce_challenge(challenge)
            .url();
        Ok(Authorization {
            client: self,
            listener,
            url,
            state,
            verifier,
        })
    }
}

impl Authorization {
    /// The page where the user signs in.
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    /// Wait for the browser to come back, then exchange its code for a token.
    pub async fn finish(self) -> Result<OAuthToken, OAuthError> {
        let code = loop {
            let (stream, _) = self
                .listener
                .accept()
                .await
                .map_err(|_| OAuthError::AuthCodeListenerTerminated)?;
            // Browsers also ask for icons and open spare connections. Those are not the answer.
            let answer = timeout(REQUEST_TIMEOUT, self.respond(stream)).await;
            if let Ok(Ok(Some(answer))) = answer {
                break answer?;
            }
        };

        let response = self
            .client
            .client
            .exchange_code(AuthorizationCode::new(code))
            .set_pkce_verifier(self.verifier)
            .request_async(&reqwest::Client::new())
            .await
            .map_err(|e| OAuthError::ExchangeCode { e: e.to_string() })?;
        self.client.build_token(response)
    }

    async fn respond(
        &self,
        mut stream: TcpStream,
    ) -> io::Result<Option<Result<String, OAuthError>>> {
        let request = read_request(&mut stream).await?;
        let answer = parse(&request, &self.client.redirect_uri, self.state.secret());
        let (status, page) = match &answer {
            Some(Ok(_)) => ("200 OK", self.client.message.as_str()),
            Some(Err(_)) => ("200 OK", self.client.refusal_message.as_str()),
            None => ("404 Not Found", ""),
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
             Connection: close\r\n\r\n{page}",
            page.len()
        );
        // A browser that hangs up early has still delivered its answer.
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        Ok(answer)
    }
}

async fn read_request(stream: &mut TcpStream) -> io::Result<String> {
    let mut request = Vec::new();
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        if request.len() > MAX_REQUEST_SIZE || stream.read_buf(&mut request).await? == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(String::from_utf8_lossy(&request).into_owned())
}

/// The code or refusal in a request, or `None` if it does not answer this sign-in.
fn parse(request: &str, redirect_uri: &str, state: &str) -> Option<Result<String, OAuthError>> {
    let target = request.strip_prefix("GET ")?.split_whitespace().next()?;
    let redirect_uri = Url::parse(redirect_uri).ok()?;
    let url = redirect_uri.join(target).ok()?;
    let value = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if url.path() != redirect_uri.path() || value("state")? != state {
        return None;
    }
    if let Some(reason) = value("error") {
        return Some(Err(OAuthError::Refused { reason }));
    }
    value("code").map(Ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::OAuthClientBuilder;

    const REDIRECT_URI: &str = "http://127.0.0.1:8898/login";

    fn parse_target(target: &str) -> Option<Result<String, OAuthError>> {
        parse(&format!("GET {target} HTTP/1.1\r\n\r\n"), REDIRECT_URI, "s")
    }

    #[test]
    fn only_the_answer_to_this_sign_in_counts() {
        assert!(matches!(parse_target("/login?code=abc&state=s"), Some(Ok(code)) if code == "abc"));
        assert!(matches!(
            parse_target("/login?error=access_denied&state=s"),
            Some(Err(OAuthError::Refused { reason })) if reason == "access_denied"
        ));
        assert!(parse_target("/login?code=abc&state=forged").is_none());
        assert!(parse_target("/login?code=abc").is_none());
        assert!(parse_target("/favicon.ico").is_none());
    }

    #[tokio::test]
    async fn a_stray_request_does_not_end_the_sign_in() {
        // A port that is free now, since this test must not depend on the real one.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .unwrap()
            .port();
        let redirect_uri = format!("http://127.0.0.1:{port}/login");
        let client = OAuthClientBuilder::new("client", &redirect_uri, vec!["streaming"])
            .with_custom_message("welcome")
            .with_refusal_message("refused")
            .build()
            .unwrap();
        let authorization = client.begin().await.unwrap();
        let state = authorization.state.secret().clone();
        assert!(authorization.url().contains(&state));
        assert!(
            !authorization
                .url()
                .contains(authorization.verifier.secret())
        );

        let browser = async {
            let get = |target: String| {
                let url = format!("http://127.0.0.1:{port}{target}");
                async move { reqwest::get(url).await.unwrap().text().await.unwrap() }
            };
            assert_eq!(get("/favicon.ico".into()).await, "");
            get(format!("/login?error=access_denied&state={state}")).await
        };
        let (result, page) = tokio::join!(authorization.finish(), browser);
        assert!(matches!(result, Err(OAuthError::Refused { .. })));
        assert_eq!(page, "refused");
    }
}
