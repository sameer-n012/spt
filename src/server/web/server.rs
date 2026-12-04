use log::{info, warn};
use reqwest::StatusCode;
use std::collections::HashMap;
use std::env;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock};

use tokio::time;

use crate::server::db::db_manager::DBManager;
use crate::server::web::reccobeats_proxy::ReccoBeatsProxy;
use crate::server::web::routes;
use crate::server::web::spt_api_proxy::ApiProxy;
use crate::util::uri_helper::{get_uri_type, UriType};

// now-playing poll interval while something plays, and while nothing does
const POLL_PLAYING: Duration = Duration::from_secs(10);
const POLL_IDLE: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub struct ServerMeta {
    pub port: u16,
    pub client_timeout: Duration,
    pub db_manager: Arc<DBManager>,
    pub reccobeats: Arc<ReccoBeatsProxy>,
    pub api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    pub next_client_id: Arc<Mutex<u64>>,
    pub last_request_time: Arc<Mutex<Instant>>,
    pub client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
}

// runs until Ctrl-C
// client_timeout: a client_id with no request for this long is removed
pub async fn start_server(
    port: u16,
    client_timeout: Duration,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let last_request_time = Arc::new(Mutex::new(Instant::now()));
    let client_last_activity = Arc::new(Mutex::new(HashMap::new()));

    let db_url = env::var("SPT_DB_URL").unwrap_or("".to_string());
    let db_port: u16 = env::var("SPT_DB_PORT")
        .unwrap_or("0".to_string())
        .parse()
        .unwrap_or(0);

    let mut db_manager = DBManager::new(db_url, db_port);
    db_manager.setup().await?;

    let reccobeats_url =
        env::var("SPT_RECCOBEATS_API_BASE_URL").unwrap_or("https://api.reccobeats.com".to_string());

    let server_meta = ServerMeta {
        port,
        client_timeout,
        db_manager: Arc::new(db_manager),
        reccobeats: Arc::new(ReccoBeatsProxy::new(reccobeats_url)),
        api_proxies: Arc::new(RwLock::new(HashMap::new())),
        next_client_id: Arc::new(Mutex::new(1)),
        last_request_time,
        client_last_activity: Arc::clone(&client_last_activity),
    };

    // one proxy per account
    // it is shared by every client_id and alive for the whole server run
    // tokens are cached per app, so today one app = one account
    let account_proxy = Arc::new(ApiProxy::new(0, Arc::clone(&server_meta.db_manager)));
    account_proxy.load_cached_auth().await;

    let routes = routes::routes(
        Arc::clone(&account_proxy),
        Arc::clone(&server_meta.api_proxies),
        Arc::clone(&server_meta.db_manager),
        Arc::clone(&server_meta.reccobeats),
        Arc::clone(&server_meta.next_client_id),
        Arc::clone(&server_meta.last_request_time),
        Arc::clone(&server_meta.client_last_activity),
    );

    let addr = SocketAddr::from(([127, 0, 0, 1], server_meta.port));
    let (addr, server) = warp::serve(routes).bind_with_graceful_shutdown(addr, async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            warn!("Failed to listen for Ctrl-C: {}.", e);
            std::future::pending::<()>().await;
        }
        info!("Server shut down by Ctrl-C.");
    });

    tokio::spawn(poll_now_playing(
        account_proxy,
        Arc::clone(&server_meta.db_manager),
        Arc::clone(&server_meta.reccobeats),
    ));
    tokio::spawn(remove_inactive_clients(
        Arc::clone(&server_meta.api_proxies),
        Arc::clone(&server_meta.client_last_activity),
        server_meta.client_timeout,
    ));

    env::set_var("SPT_RUST_APP_SERVER_RUNNING", "1"); // TODO delete (unsafe)

    info!("Server running at http://{}/.", addr);

    server.await;

    Ok(())
}

// client_ids map onto the account proxy, so removing one only drops the map entry
async fn remove_inactive_clients(
    api_proxies: Arc<RwLock<HashMap<u64, Arc<ApiProxy>>>>,
    client_last_activity: Arc<Mutex<HashMap<u64, Instant>>>,
    client_timeout: Duration,
) {
    let mut interval = time::interval(POLL_IDLE);
    loop {
        interval.tick().await;
        let mut last_activity = client_last_activity.lock().await;
        let mut proxies = api_proxies.write().await;
        last_activity.retain(|id, last| {
            let active = last.elapsed() <= client_timeout;
            if !active {
                proxies.remove(id);
                info!("Removed inactive client_id {} due to inactivity.", id);
            }
            active
        });
    }
}

// polls the account all the time, also when no cli client is connected, so play counts
// cover listening in other spotify apps; slower while nothing plays
async fn poll_now_playing(
    proxy: Arc<ApiProxy>,
    db_manager: Arc<DBManager>,
    reccobeats: Arc<ReccoBeatsProxy>,
) {
    loop {
        let playing = update_now_playing(&proxy, &db_manager, &reccobeats).await;
        time::sleep(if playing { POLL_PLAYING } else { POLL_IDLE }).await;
    }
}

// one poll, true if something is playing
async fn update_now_playing(
    proxy: &ApiProxy,
    db_manager: &DBManager,
    reccobeats: &ReccoBeatsProxy,
) -> bool {
    // before the first sign-in a request would open the browser
    if !proxy.is_signed_in().await {
        return false;
    }
    let Some(user_id) = proxy.account_id().await else {
        return false;
    };

    let params = HashMap::from([("additional_types".to_string(), "track,episode".to_string())]);
    // 204 = nothing playing
    let Ok((StatusCode::OK, json)) = proxy.get("me/player/currently-playing", Some(params)).await
    else {
        return false;
    };
    let Some(uri) = json["item"]["uri"].as_str() else {
        return false;
    };

    // analytics rows reference tracks/episodes, so cache the item first
    if !db_manager.check_item_in_db(uri).await.unwrap_or(true) {
        if let Err(e) = db_manager.cache_item_from_api(uri, &json["item"]).await {
            warn!("Failed to cache now playing item {}: {}.", uri, e);
        } else if matches!(get_uri_type(uri), UriType::Track) {
            reccobeats.cache_audio_features(db_manager, uri).await;
        }
    }

    // a paused item is still recorded (position kept), but polled at the idle rate
    let position = json["progress_ms"].as_i64().unwrap_or(0);
    if let Err(e) = db_manager.update_now_playing(&user_id, uri, position).await {
        warn!("Failed to update now playing for {}: {}.", uri, e);
    }
    return json["is_playing"].as_bool().unwrap_or(false);
}
