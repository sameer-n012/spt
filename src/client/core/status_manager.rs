use crate::client::local_api_proxy::ApiProxy;

#[derive(Debug)]
pub struct StatusManager<'a> {
    #[allow(dead_code)] // TODO remove when implemented
    api_manager: &'a mut ApiProxy,
}

impl<'a> StatusManager<'a> {
    pub fn new(api_manager: &'a mut ApiProxy) -> Self {
        return StatusManager { api_manager };
    }
}
