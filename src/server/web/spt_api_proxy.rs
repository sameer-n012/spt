use crate::server::db::db_manager::DBManager;
use crate::util::errors::{self, ApiError};
use base64::{engine::general_purpose, Engine};
use log::{debug, error, info, warn};
use rand::Rng;
use reqwest::{Client, Method, StatusCode};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::env;
use std::iter;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::{Mutex, Notify, RwLock};
use url::Url;

#[derive(Debug, Clone)]
struct AuthInfo {
    // these should be locked together
    access_token: Option<(String, SystemTime)>, // (token, expiry time)
    refresh_token: Option<String>,
    cb_auth_code: Option<String>,
}

#[derive(Debug)]
pub struct ApiProxy {
    client: Client,

    application_id: String,
    // application_secret: String,
    scope: String,

    base_url: String,
    callback_url: String,
    backoff: RwLock<SystemTime>, // time to start api calls again

    // id of this proxy for logs and oauth state
    user_client_id: u64,
    auth_info: RwLock<AuthInfo>,
    pub cb_auth_notifier: Arc<Notify>,
    auth_lock: Mutex<()>,               // stops concurrent auth/reauth flows
    account_id: RwLock<Option<String>>, // from GET /me, fetched on first use

    db_manager: Arc<DBManager>, // used to cache/restore OAuth tokens across server restarts
}

// player commands (play, pause, next, ...) return 200 with an empty or plain-text id body,
// not the 204 the spec says, so only json content types are parsed strictly
async fn read_json(response: reqwest::Response) -> Result<Value, ApiError> {
    let is_json = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("json"));
    let text = response
        .text()
        .await
        .map_err(|_| ApiError::ResponseParseError)?;
    if text.trim().is_empty() {
        return Ok(serde_json::json!({}));
    } else if !is_json {
        return Ok(Value::String(text));
    }
    return serde_json::from_str(&text).map_err(|_| {
        warn!("Failed to parse response body as json: {:.200}", text);
        ApiError::ResponseParseError
    });
}

fn systemtime_to_unix(t: SystemTime) -> i64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn unix_to_systemtime(secs: i64) -> SystemTime {
    if secs <= 0 {
        return SystemTime::UNIX_EPOCH;
    }
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs as u64)
}

impl ApiProxy {
    pub fn new(user_client_id: u64, db_manager: Arc<DBManager>) -> Self {
        let client_id =
            env::var("SPT_SPOTIFY_API_CLIENT_ID").expect("SPT_SPOTIFY_API_CLIENT_ID must be set");
        // let client_secret =
        //     env::var("SPT_API_CLIENT_SECRET").expect("SPT_API_CLIENT_SECRET must be set");
        let base_url =
            env::var("SPT_SPOTIFY_API_BASE_URL").expect("SPT_SPOTIFY_API_BASE_URL must be set");
        let callback_url =
            env::var("SPT_SERVER_CALLBACK_URL").expect("SPT_SERVER_CALLBACK_URL must be set");
        let scope = env::var("SPT_SPOTIFY_API_SCOPE").expect("SPT_SPOTIFY_API_SCOPE must be set");

        return ApiProxy {
            client: Client::new(),

            application_id: client_id,
            // application_secret: client_secret,
            scope,

            base_url,
            callback_url,
            backoff: RwLock::new(SystemTime::now()),

            user_client_id,
            auth_info: RwLock::new(AuthInfo {
                access_token: None,
                refresh_token: None,
                cb_auth_code: None,
            }),
            cb_auth_notifier: Arc::new(Notify::new()),
            auth_lock: Mutex::new(()),
            account_id: RwLock::new(None),

            db_manager,
        };
    }

    // Restores a previously cached refresh/access token for this Spotify app registration, if
    // one was saved by a prior run. Dev/test convenience so the browser-based authorization
    // flow doesn't have to be repeated after every server restart. Best-effort: any DB error is
    // logged and ignored, falling back to the normal auth() flow on first use.
    pub async fn load_cached_auth(&self) {
        let cached = match self
            .db_manager
            .load_cached_auth_tokens(&self.application_id)
            .await
        {
            Ok(cached) => cached,
            Err(e) => {
                warn!(
                    "Client {} failed to load cached auth tokens: {}.",
                    self.user_client_id, e
                );
                return;
            }
        };

        let Some((access_token, access_token_expiry, refresh_token)) = cached else {
            debug!(
                "Client {} found no cached auth tokens for this app.",
                self.user_client_id
            );
            return;
        };

        let mut auth_info = self.auth_info.write().await;
        auth_info.refresh_token = Some(refresh_token);

        // Only reuse the cached access token if it hasn't expired yet; otherwise leave it
        // unset so validate_auth() falls through to reauth() using the refresh token above.
        if let (Some(token), Some(expiry)) = (access_token, access_token_expiry) {
            let expiry = unix_to_systemtime(expiry);
            if expiry > SystemTime::now() {
                auth_info.access_token = Some((token, expiry));
            }
        }

        info!(
            "Client {} restored cached auth tokens from a previous session.",
            self.user_client_id
        );
    }

    // Persists the current in-memory tokens so a future run of load_cached_auth() can restore
    // them. Best-effort: failures are logged, not propagated, since caching is a dev/test
    // convenience and shouldn't block the actual auth flow.
    async fn persist_auth_tokens(&self) {
        let (access_token, refresh_token) = {
            let auth_info = self.auth_info.read().await;
            (
                auth_info.access_token.clone(),
                auth_info.refresh_token.clone(),
            )
        };

        let Some(refresh_token) = refresh_token else {
            return;
        };

        let (access_token_str, access_token_expiry) = match &access_token {
            Some((token, expiry)) => (Some(token.as_str()), Some(systemtime_to_unix(*expiry))),
            None => (None, None),
        };

        if let Err(e) = self
            .db_manager
            .save_cached_auth_tokens(
                &self.application_id,
                access_token_str,
                access_token_expiry,
                &refresh_token,
                systemtime_to_unix(SystemTime::now()),
            )
            .await
        {
            warn!(
                "Client {} failed to cache auth tokens: {}.",
                self.user_client_id, e
            );
        }
    }

    // false until the first sign-in (no cached or new refresh token)
    // background work checks it, so never opens browser by itself
    pub async fn is_signed_in(&self) -> bool {
        return self.auth_info.read().await.refresh_token.is_some();
    }

    // signed-in user's account_id, fetches GET /me and saves the users row on first call
    pub fn auth_state(&self) -> String {
        return self.user_client_id.to_string();
    }

    pub async fn account_id(&self) -> Option<String> {
        if let Some(id) = self.account_id.read().await.clone() {
            return Some(id);
        }

        let json = match self.get("me", None).await {
            Ok((StatusCode::OK, json)) => json,
            res => {
                warn!(
                    "Client {} failed to get current user: {:?}.",
                    self.user_client_id,
                    res.map(|r| r.0)
                );
                return None;
            }
        };

        let (Some(account_id), Some(spotify_id)) =
            (json["account_id"].as_str(), json["id"].as_str())
        else {
            warn!(
                "Client {} got current user without account_id/id.",
                self.user_client_id
            );
            return None;
        };
        let display_name = json["display_name"].as_str().unwrap_or(spotify_id);

        if let Err(e) = self
            .db_manager
            .save_signed_in_user(account_id, spotify_id, display_name)
            .await
        {
            warn!(
                "Client {} failed to save current user: {}.",
                self.user_client_id, e
            );
        }

        *self.account_id.write().await = Some(account_id.to_string());
        return Some(account_id.to_string());
    }

    pub async fn set_cb_auth_code(&self, code: String) {
        let mut auth_info = self.auth_info.write().await;
        auth_info.cb_auth_code = Some(code);
        self.cb_auth_notifier.notify_one();
    }

    pub async fn unset_cb_auth_code(&self) {
        let mut auth_info = self.auth_info.write().await;
        auth_info.cb_auth_code = None;
    }

    pub async fn execute_backoff(&self) -> Result<(), ApiError> {
        // copy the time out so the lock isn't held while sleeping
        let backoff = *self.backoff.read().await;

        // backoff if necessary
        match backoff.duration_since(SystemTime::now()) {
            Ok(duration) => {
                debug!("Client {} entering backoff loop.", self.user_client_id);

                tokio::time::sleep(duration).await;

                return Ok(());
            }
            Err(_) => {
                return Ok(()); // no backoff needed
            }
        }

        // send sample API call
        // let url = format!("{}/markets", self.base_url);

        // let auth_info = self.auth_info.read().await;

        // let request = self
        //     .client
        //     .get(&url)
        //     .bearer_auth(&auth_info.access_token.clone().unwrap().0);

        // let response = match request.send().await {
        //     Ok(res) => res,
        //     Err(_) => return Err(ApiError::BackoffError),
        // };
        // let status = response.status();

        // // check if still rate limited
        // match status.as_u16() {
        //     429 => {
        //         if let Some(retry_after) = response
        //             .headers()
        //             .get("Retry-After")
        //             .and_then(|header| header.to_str().ok())
        //             .and_then(|value| value.parse::<u64>().ok())
        //         {
        //             *backoff = SystemTime::now() + Duration::from_secs(retry_after);
        //         } else {
        //             *backoff = SystemTime::now() + Duration::from_secs(5);
        //             // default backoff
        //         }
        //         continue; // Retry after the backoff
        //     }
        //     200 => {
        //         return Ok(());
        //     }
        //     _ => {
        //         return Err(errors::return_response_error(status));
        //     }
        // }
        // }
    }

    fn gen_random_state(&self, len: usize) -> String {
        const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let mut rng = rand::thread_rng();
        let one_char = || CHARSET[rng.gen_range(0..CHARSET.len())] as char;
        iter::repeat_with(one_char).take(len).collect()
    }

    fn gen_challenge(&self, state: &String) -> String {
        let mut sha = Sha256::new();
        sha.update(state.as_bytes());

        // let b64_engine = engine::GeneralPurpose::new(&alphabet::URL_SAFE, general_purpose::NO_PAD);
        // return b64_engine.encode(sha.finalize());
        return general_purpose::URL_SAFE_NO_PAD.encode(sha.finalize());
    }

    async fn auth(&self) -> Result<StatusCode, ApiError> {
        // self.execute_backoff().await?;

        info!(
            "Client {} attempting to aunthenticate.",
            self.user_client_id
        );

        // generate state and challenge
        let state = self.gen_random_state(64);
        let challenge = self.gen_challenge(&state);

        let sent_state = self.auth_state();

        // request parameters
        let params = vec![
            ("response_type", "code"),
            ("client_id", &self.application_id),
            ("redirect_uri", &self.callback_url),
            ("scope", &self.scope),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &sent_state),
        ];

        let url = match Url::parse_with_params("https://accounts.spotify.com/authorize", &params) {
            Ok(parsed_url) => Into::<String>::into(parsed_url),
            Err(_) => return Err(ApiError::RequestError),
        };

        if open::that(url).is_err() {
            return Err(ApiError::BrowserError);
        }

        let code: String = {
            self.cb_auth_notifier.notified().await;

            let mut auth_info = self.auth_info.write().await;

            auth_info
                .cb_auth_code
                .take()
                .ok_or(ApiError::InternalServerError)?
        };

        debug!(
            "Client {} received callback authentication code.",
            self.user_client_id
        );

        // request parameters
        let params = [
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &self.callback_url),
            ("code_verifier", &state),
            ("client_id", &self.application_id),
        ];

        // send request
        let request = self
            .client
            .post("https://accounts.spotify.com/api/token")
            .form(&params);

        let response = match request.send().await {
            Ok(res) => res,
            Err(_) => return Err(ApiError::RequestError),
        };

        // shouldn't need to unset since we take() earlier
        // self.unset_cb_auth_code().await;

        let status = response.status();

        if status.is_success() {
            // parse response json
            let json = match response.json::<Value>().await {
                Ok(data) => data,
                Err(_) => {
                    return Err(ApiError::ResponseParseError);
                }
            };

            // update access token, expiry time, and refresh token
            let access_token = match json["access_token"].as_str() {
                Some(token) => token.to_string(),
                None => return Err(ApiError::ResponseDataError),
            };

            let expires_in = match json["expires_in"].as_u64() {
                Some(exp) => exp,
                None => return Err(ApiError::ResponseDataError),
            };

            let refresh_token = match json["refresh_token"].as_str() {
                Some(token) => token.to_string(),
                None => return Err(ApiError::ResponseDataError),
            };

            let duration = SystemTime::now() + Duration::new(expires_in, 0);

            {
                let mut auth_info = self.auth_info.write().await;

                auth_info.access_token = Some((access_token, duration));
                auth_info.refresh_token = Some(refresh_token);
            }

            info!(
                "Client {} successfully aunthenticated.",
                self.user_client_id
            );

            self.persist_auth_tokens().await;

            return Ok(status);
        }

        error!("Client {} failed to authenticate.", self.user_client_id);

        {
            let mut auth_info = self.auth_info.write().await;
            auth_info.access_token = None;
            auth_info.refresh_token = None;
        }
        self.unset_cb_auth_code().await;

        Err(errors::return_response_error(status))
    }

    pub async fn validate_auth(&self) -> Result<StatusCode, ApiError> {
        // one auth at a time, later callers see the new token
        let _auth_guard = self.auth_lock.lock().await;

        let (at, rt) = {
            let auth_info = self.auth_info.read().await;
            (
                auth_info.access_token.clone(),
                auth_info.refresh_token.clone(),
            )
        };

        if at.is_none() || at.unwrap().1 < SystemTime::now() {
            if rt.is_none() {
                return self.auth().await;
            } else {
                match self.reauth().await {
                    Ok(status) => return Ok(status),
                    Err(_) => {
                        return self.auth().await;
                    }
                }
            }
        }

        return Ok(StatusCode::OK);
    }

    // Method for refreshing the Spotify API token
    pub async fn reauth(&self) -> Result<StatusCode, ApiError> {
        // self.execute_backoff().await?;

        info!(
            "Client {} attempting to reaunthenticate.",
            self.user_client_id
        );

        // ensure refresh token is present
        let refresh_token = {
            let auth_info = self.auth_info.read().await;
            auth_info.refresh_token.clone()
        };
        let refresh_token = match refresh_token {
            Some(token) => token,
            None => return self.auth().await,
        };

        // request parameters
        let params = [
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh_token),
            ("client_id", &self.application_id),
        ];

        // send request
        let request = self
            .client
            .post("https://accounts.spotify.com/api/token")
            .form(&params);

        let response = match request.send().await {
            Ok(res) => res,
            Err(_) => return Err(ApiError::RequestError),
        };

        let status = response.status();

        // success response
        if status.is_success() {
            // parse json response
            let json = match response.json::<Value>().await {
                Ok(data) => data,
                Err(_) => {
                    return Err(ApiError::ResponseParseError);
                }
            };

            // update access token and expiry time
            let access_token = match json["access_token"].as_str() {
                Some(token) => token.to_string(),
                None => return Err(ApiError::ResponseDataError),
            };

            let expires_in = match json["expires_in"].as_u64() {
                Some(exp) => exp,
                None => return Err(ApiError::ResponseDataError),
            };

            let duration = SystemTime::now() + Duration::new(expires_in, 0);

            {
                let mut auth_info = self.auth_info.write().await;

                auth_info.access_token = Some((access_token, duration));
                auth_info.refresh_token = Some(refresh_token);

                // update refresh token if new one is provided
                if let Some(refresh_token) = json["refresh_token"].as_str() {
                    auth_info.refresh_token = Some(refresh_token.to_string());
                }
            }

            info!(
                "Client {} successfully reaunthenticated.",
                self.user_client_id
            );

            self.persist_auth_tokens().await;

            return Ok(status);
        }

        // non-success response
        warn!("Client {} failed to reaunthenticate.", self.user_client_id);

        {
            let mut auth_info = self.auth_info.write().await;
            auth_info.access_token = None;
            auth_info.refresh_token = None;
        }
        self.unset_cb_auth_code().await;

        // 400 is Spotify's invalid_grant response -> refresh token is revoked
        // or out of date (6 months). drop cached copy so future startups go
        // to browser auth.
        if status == StatusCode::BAD_REQUEST {
            if let Err(e) = self
                .db_manager
                .delete_cached_auth_tokens(&self.application_id)
                .await
            {
                warn!(
                    "Client {} failed to clear cached auth tokens after invalid_grant: {}.",
                    self.user_client_id, e
                );
            }
        }

        return Err(errors::return_response_error(status));
    }

    // sends one request to the spotify api, shared by get/post/put/delete
    async fn send(
        &self,
        method: Method,
        endpoint: &str,
        body: Option<Value>,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        let url = format!("{}/{}", self.base_url, endpoint);
        let params = params.unwrap_or_default();

        // second attempt only runs after a 401, with a refreshed token
        for attempt in 0..2 {
            self.execute_backoff().await?;
            self.validate_auth().await?;

            let access_token = self.auth_info.read().await.access_token.clone();

            info!("Client {} sending request to {}.", self.user_client_id, url);

            let mut request = self
                .client
                .request(method.clone(), &url)
                .query(&params)
                .bearer_auth(access_token.ok_or(ApiError::NoAccessToken)?.0);
            if let Some(body) = &body {
                request = request.json(body);
            }

            let response = match request.send().await {
                Ok(res) => res,
                Err(_) => return Err(ApiError::RequestError),
            };

            let status = response.status();

            if status.is_success() {
                info!(
                    "Client {} received response from {} with status {}.",
                    self.user_client_id, url, status
                );
            } else {
                warn!(
                    "Client {} received response from {} with status {}.",
                    self.user_client_id, url, status
                );
            }

            // match status code
            match status.as_u16() {
                // 201 for create playlist, add playlist items
                200 | 201 => return Ok((status, read_json(response).await?)),
                204 => return Ok((status, serde_json::json!({}))),
                401 if attempt == 0 => {
                    // token rejected before its expiry, drop it so validate_auth refreshes
                    self.auth_info.write().await.access_token = None;
                }
                401 => return Err(ApiError::InvalidAccessToken),
                429 => {
                    // backoff if rate limited, 5s default
                    let retry_after = response
                        .headers()
                        .get("Retry-After")
                        .and_then(|header| header.to_str().ok())
                        .and_then(|value| value.parse::<u64>().ok())
                        .unwrap_or(5);
                    *self.backoff.write().await =
                        SystemTime::now() + Duration::from_secs(retry_after);

                    return Err(ApiError::ResponseError429);
                }
                _ => return Err(errors::return_response_error(status)),
            }
        }

        return Err(ApiError::InvalidAccessToken);
    }

    // Method for sending GET requests to the Spotify API
    pub async fn get(
        &self,
        endpoint: &str,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        return self.send(Method::GET, endpoint, None, params).await;
    }

    // Method for sending POST requests to the Spotify API
    pub async fn post(
        &self,
        endpoint: &str,
        body: Option<Value>,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        return self.send(Method::POST, endpoint, body, params).await;
    }

    // Method for sending PUT requests to the Spotify API
    pub async fn put(
        &self,
        endpoint: &str,
        body: Option<Value>,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        return self.send(Method::PUT, endpoint, body, params).await;
    }

    // Method for sending DELETE requests to the Spotify API
    pub async fn delete(
        &self,
        endpoint: &str,
        body: Option<Value>,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        return self.send(Method::DELETE, endpoint, body, params).await;
    }

    // Example method to get devices (for demonstration purposes)
    // pub async fn get_devices(&self) -> Result<(StatusCode, serde_json::Value), Error> {
    //     self.get("me/player/devices", None).await
    // }
}
