pub mod command;
pub mod config;
pub mod migrate;
pub mod model;
pub mod toggl;

pub const VERSION: &str = match option_env!("TOGGL_VERSION") {
    Some(version) => version,
    None => "0.0.0-dev",
};

fn http_agent() -> ureq::Agent {
    use ureq::config::RedirectAuthHeaders;
    use ureq::tls::{RootCerts, TlsConfig};

    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .redirect_auth_headers(RedirectAuthHeaders::SameHost)
        .build()
        .into()
}
