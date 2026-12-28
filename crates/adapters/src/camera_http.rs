//! Talks to the web server inside the camera.

use std::io::Read as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::ops::ControlFlow;
use std::time::Duration;

use flashback_ports::camera::{CameraWeb, WebError};
use ureq::{Agent, Error};

const NAME: &str = "flashback-open-client";
const TIMEOUT: Duration = Duration::from_secs(5);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest pause within a download.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(30);
/// For requests that may not wait, all together.
const SHORT_TIMEOUT: Duration = Duration::from_millis(2500);
const BUFFER: usize = 64 * 1024;

pub struct HttpCamera {
    agent: Agent,
    /// Send everything here instead of to the camera.
    instead: Option<SocketAddr>,
}

impl HttpCamera {
    pub fn new() -> Self {
        let config = Agent::config_builder()
            .user_agent(NAME)
            // The camera is on the local network; a proxy cannot reach it.
            .proxy(None)
            .max_redirects(0)
            .timeout_connect(Some(TIMEOUT))
            .timeout_send_request(Some(TIMEOUT))
            .timeout_recv_response(Some(ANSWER_TIMEOUT))
            .timeout_per_read(Some(SILENCE_TIMEOUT))
            .build();
        Self {
            agent: config.new_agent(),
            instead: None,
        }
    }

    /// Talks to this address, whatever the camera's address is.
    pub fn at(address: SocketAddr) -> Self {
        Self {
            instead: Some(address),
            ..Self::new()
        }
    }

    fn url(&self, camera: Ipv4Addr, path: &str) -> String {
        match self.instead {
            Some(address) => format!("http://{address}{path}"),
            None => format!("http://{camera}{path}"),
        }
    }
}

impl Default for HttpCamera {
    fn default() -> Self {
        Self::new()
    }
}

fn web_error(error: Error) -> WebError {
    match error {
        Error::StatusCode(code) => WebError::Status(code),
        error => WebError::Unreachable(error.to_string()),
    }
}

impl CameraWeb for HttpCamera {
    fn get(&self, camera: Ipv4Addr, path: &str) -> Result<Vec<u8>, WebError> {
        let mut reply = self
            .agent
            .get(self.url(camera, path))
            .call()
            .map_err(web_error)?;
        reply
            .body_mut()
            .with_config()
            .read_to_vec()
            .map_err(web_error)
    }

    fn download(
        &self,
        camera: Ipv4Addr,
        path: &str,
        receive: &mut dyn FnMut(&[u8]) -> ControlFlow<()>,
    ) -> Result<(), WebError> {
        let mut reply = self
            .agent
            .get(self.url(camera, path))
            .call()
            .map_err(web_error)?;
        let mut reader = reply.body_mut().as_reader();
        let mut buffer = vec![0; BUFFER];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(count) => {
                    if receive(&buffer[..count]).is_break() {
                        return Err(WebError::Stopped);
                    }
                }
                Err(error) => return Err(web_error(Error::from(error))),
            }
        }
    }

    fn delete(&self, camera: Ipv4Addr, path: &str) -> Result<(), WebError> {
        self.agent
            .delete(self.url(camera, path))
            .call()
            .map_err(web_error)?;
        Ok(())
    }

    fn post(&self, camera: Ipv4Addr, path: &str) -> Result<(), WebError> {
        self.agent
            .post(self.url(camera, path))
            .config()
            .timeout_global(Some(SHORT_TIMEOUT))
            .build()
            .send_empty()
            .map_err(web_error)?;
        Ok(())
    }
}
