// use once_cell::sync::OnceCell;
use crate::util::errors::{self, return_response_code, ApiError};
use log::{debug, error, info};
use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug)]
pub struct ApiProxy {
    client: Client,
    // 0 = no client_id yet (the server gives out ids from 1). atomic, so that a request
    // with &self can get a new id when the server forgot the old one
    client_id: AtomicU64,
    base_url: String,
    max_server_retries: u8,
}

impl ApiProxy {
    pub fn new(base_url: String, max_server_retries: u8) -> Self {
        return ApiProxy {
            client: Client::new(),
            client_id: AtomicU64::new(0),
            base_url,
            max_server_retries,
        };
    }

    // for the cli
    pub fn from_env() -> Self {
        let base_url = env::var("SPT_SERVER_BASE_URL").expect("SPT_SERVER_BASE_URL must be set");
        let max_server_retries = env::var("SPT_MAX_SERVER_RETRIES")
            .expect("SPT_MAX_SERVER_RETRIES must be set")
            .parse::<u8>()
            .unwrap();
        return ApiProxy::new(base_url, max_server_retries);
    }

    pub async fn setup(&self) -> Result<(), ApiError> {
        // This method is  used to perform any setup required for the API manager
        debug!("Setting up client API proxy.");

        self.check_server(0).await?;
        return self.register().await;
    }

    // gets a new client_id from the server's /init
    async fn register(&self) -> Result<(), ApiError> {
        let client_id =
            ApiProxy::get_client_id(&self.client, format!("{}/{}", self.base_url, "init")).await;

        match client_id {
            Ok(id) => match id.trim_matches('"').parse::<u64>() {
                Ok(parsed_id) if parsed_id > 0 => {
                    info!("Client recieved client_id {} from server.", parsed_id);
                    self.client_id.store(parsed_id, Ordering::Relaxed);
                    return Ok(());
                }
                _ => {
                    error!("Client recieved invalid client_id from server.");
                    return Err(ApiError::ResponseDataError);
                }
            },
            Err(e) => {
                error!(
                    "Client requested client_id and received response from server with status {}.",
                    return_response_code(e)
                );
                return Err(ApiError::InternalServerError);
            }
        }
    }

    async fn get_client_id(client: &Client, url: String) -> Result<String, ApiError> {
        debug!("Client requesting client_id from server.");

        let response = client.get(&url).send().await;
        if let Ok(response) = response {
            let status = response.status();

            // match status code
            match status.as_u16() {
                200 => {
                    let json = match response.json::<Value>().await {
                        Ok(data) => data,
                        Err(_) => {
                            return Err(ApiError::ResponseParseError);
                        }
                    };
                    return Ok(json["client_id"].to_string());
                }
                _ => Err(errors::return_response_error(status)),
            }
        } else {
            return Err(ApiError::InternalServerError);
        }
    }

    // Method to check if server is running, and if not, start it
    pub async fn check_server(&self, retry: u8) -> Result<(), ApiError> {
        let url = format!("{}/ping", self.base_url);

        let response = self.client.get(&url).send().await;

        if response.is_ok() && response.unwrap().status().as_u16() == 200 {
            info!("Client found server running.");
            return Ok(());
        } else {
            if retry >= self.max_server_retries {
                return Err(ApiError::ResponseError503);
            }
            info!("Client found server down.");
            // let _ = start_server(self.server_port, self.server_timeout).await;
            // Command::new("sh")
            //     .arg("start_server.sh")
            //     .spawn()
            //     .expect("Failed to start server script");
            // self.check_server(retry + 1).await?;
            return Err(ApiError::ResponseError503);
        }
    }

    // sends a request to the local server, with our client_id added to the query.
    // a 401 means the server forgot our client_id (inactivity), so get a new one and
    // send once more
    async fn send(
        &self,
        method: Method,
        endpoint: &str,
        body: Option<Value>,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        let params = params.unwrap_or_default();
        let body = body.unwrap_or(json!({}));
        match self.send_once(&method, endpoint, &body, &params).await {
            Err(ApiError::ResponseError401) => {
                info!("Server does not know our client_id, requesting a new one.");
                self.register().await?;
                return self.send_once(&method, endpoint, &body, &params).await;
            }
            res => return res,
        }
    }

    // GET has no body, the others always send json
    async fn send_once(
        &self,
        method: &Method,
        endpoint: &str,
        body: &Value,
        params: &HashMap<String, String>,
    ) -> Result<(StatusCode, Value), ApiError> {
        let client_id = self.client_id.load(Ordering::Relaxed);
        if client_id == 0 {
            return Err(ApiError::InvalidAccessToken);
        }

        let url = format!("{}/{}", self.base_url, endpoint);
        let mut q_params = params.clone();
        q_params.insert("client_id".to_string(), client_id.to_string());

        let mut request = self.client.request(method.clone(), &url).query(&q_params);
        if *method != Method::GET {
            request = request.json(body);
        }

        let response = match request.send().await {
            Ok(res) => res,
            Err(_) => return Err(ApiError::RequestError),
        };

        let status = response.status();
        match status.as_u16() {
            200 => match response.json::<Value>().await {
                Ok(json) => Ok((status, json)),
                Err(_) => Err(ApiError::ResponseParseError),
            },
            204 => Ok((status, json!({}))),
            _ => Err(errors::return_response_error(status)),
        }
    }

    pub async fn get(
        &self,
        endpoint: &str,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        return self.send(Method::GET, endpoint, None, params).await;
    }

    pub async fn post(
        &self,
        endpoint: &str,
        body: Option<Value>,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        return self.send(Method::POST, endpoint, body, params).await;
    }

    pub async fn put(
        &self,
        endpoint: &str,
        body: Option<Value>,
        params: Option<HashMap<String, String>>,
    ) -> Result<(StatusCode, Value), ApiError> {
        return self.send(Method::PUT, endpoint, body, params).await;
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::cli::eval::PlayerApi;
    use crate::client::core::playback_manager::PlaybackManager;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Barrier;
    use tokio::time::timeout;
    use warp::Filter;

    // no env vars are needed
    // two requests on one proxy run at the same time, the fake server only
    // answers when both have arrived
    #[tokio::test]
    async fn concurrent_requests() {
        let both = Arc::new(Barrier::new(2));
        let ping = warp::path("ping").map(|| "pong");
        let init = warp::path("init").map(|| warp::reply::json(&json!({"client_id": 7})));
        let api = warp::path("api").and_then(move || {
            let both = Arc::clone(&both);
            async move {
                both.wait().await;
                Ok::<_, warp::Rejection>(warp::reply::json(&json!({"queue": [], "devices": []})))
            }
        });
        let (addr, server) = warp::serve(ping.or(init).or(api)).bind_ephemeral(([127, 0, 0, 1], 0));
        tokio::spawn(server);

        let proxy = Arc::new(ApiProxy::new(format!("http://{}", addr), 0));
        proxy.setup().await.unwrap();

        // spawn needs Send futures, as in the gui
        let other = Arc::clone(&proxy);
        let queue = tokio::spawn(async move { PlaybackManager::new(&other).queue().await });
        let devices = timeout(
            Duration::from_secs(5),
            PlaybackManager::new(&proxy).devices(),
        )
        .await
        .expect("requests ran one after the other");
        assert!(devices.unwrap().is_empty());
        assert!(queue.await.unwrap().unwrap().is_empty());
    }
}
