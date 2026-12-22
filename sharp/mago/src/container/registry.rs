//! A registry's HTTP API, as .NET's `PublishContainer` speaks it over `HttpClient`: pull a manifest or a blob, mount or
//! upload a blob, put a manifest.
//!
//! The login is Docker's own: `config.json` in `$DOCKER_CONFIG` or `~/.docker`, whose `credHelpers` and `credsStore`
//! name a program `docker-credential-<name>`, or whose `auths` hold the login itself. A registry answers a request with
//! `401` and the way to log in, which is `Basic` or a `Bearer` token fetched from the realm it names.

use std::fs::File;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;

use mago_database::process;
use mago_hash::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;

/// The registry a name with no registry belongs to, which is served from another host.
const DOCKER_HUB: &str = "docker.io";
const DOCKER_HUB_HOST: &str = "registry-1.docker.io";

/// The manifest types a registry may answer with.
const MANIFEST_TYPES: &str = "application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, \
     application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json";

/// An image in a registry: `registry/repository:tag` or `registry/repository@digest`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub registry: String,
    pub repository: String,
    pub reference: String,
}

impl Reference {
    /// The reference `text` names, with `latest` for a name that has no tag or digest.
    ///
    /// # Errors
    ///
    /// Returns the refusal when `text` is empty.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.is_empty() {
            return Err("An image needs a name.".to_owned());
        }
        let (name, reference) = match text.split_once('@') {
            Some((name, digest)) => (name, digest.to_owned()),
            None => {
                let last = text.rsplit('/').next().unwrap_or(text);
                match last.rsplit_once(':') {
                    Some((_, tag)) => (&text[..text.len() - tag.len() - 1], tag.to_owned()),
                    None => (text, "latest".to_owned()),
                }
            }
        };
        let (registry, repository) = match name.split_once('/') {
            Some((first, rest)) if first.contains('.') || first.contains(':') || first == "localhost" => {
                (first.to_owned(), rest.to_owned())
            }
            Some(_) => (DOCKER_HUB.to_owned(), name.to_owned()),
            None => (DOCKER_HUB.to_owned(), format!("library/{name}")),
        };

        Ok(Self { registry, repository, reference })
    }

    /// The image with another tag or digest.
    #[must_use]
    pub fn with_reference(&self, reference: &str) -> Self {
        Self { registry: self.registry.clone(), repository: self.repository.clone(), reference: reference.to_owned() }
    }
}

impl std::fmt::Display for Reference {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let separator = if self.reference.starts_with("sha256:") { '@' } else { ':' };

        write!(formatter, "{}/{}{separator}{}", self.registry, self.repository, self.reference)
    }
}

/// What a registry answers a manifest request with.
pub struct Manifest {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// Docker's `config.json`, which holds the logins.
#[derive(Debug, Default)]
pub struct DockerConfig {
    auths: HashMap<String, String>,
    helpers: HashMap<String, String>,
    store: Option<String>,
}

impl DockerConfig {
    /// The `config.json` of `$DOCKER_CONFIG` or `~/.docker`, empty when there is none.
    #[must_use]
    pub fn read() -> Self {
        let folder = std::env::var_os("DOCKER_CONFIG")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".docker")));
        let Some(folder) = folder else {
            return Self::default();
        };
        let Ok(bytes) = std::fs::read(folder.join("config.json")) else {
            return Self::default();
        };

        Self::from_json(&bytes)
    }

    /// The logins `json` holds.
    #[must_use]
    pub fn from_json(json: &[u8]) -> Self {
        let Ok(value) = serde_json::from_slice::<Value>(json) else {
            return Self::default();
        };
        let strings = |key: &str, field: Option<&str>| -> HashMap<String, String> {
            value
                .get(key)
                .and_then(Value::as_object)
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(|(name, entry)| {
                            let text = match field {
                                Some(field) => entry.get(field)?.as_str()?,
                                None => entry.as_str()?,
                            };

                            Some((name.clone(), text.to_owned()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };

        Self {
            auths: strings("auths", Some("auth")),
            helpers: strings("credHelpers", None),
            store: value.get("credsStore").and_then(Value::as_str).map(str::to_owned),
        }
    }

    /// The user and secret the config holds for `registry`, or none.
    #[must_use]
    pub fn login(&self, registry: &str) -> Option<(String, String)> {
        let names = names_of(registry);
        if let Some(helper) = names.iter().find_map(|name| self.helpers.get(name)) {
            return helper_login(helper, registry);
        }
        if let Some(login) = names.iter().find_map(|name| self.auths.get(name)).and_then(|auth| decode(auth)) {
            return Some(login);
        }

        self.store.as_deref().and_then(|helper| helper_login(helper, registry))
    }
}

/// The names Docker's config may hold `registry` under.
fn names_of(registry: &str) -> Vec<String> {
    if registry == DOCKER_HUB {
        return vec![DOCKER_HUB.to_owned(), "https://index.docker.io/v1/".to_owned(), "index.docker.io".to_owned()];
    }

    vec![registry.to_owned(), format!("https://{registry}"), format!("http://{registry}")]
}

/// The user and secret in `auth`, the base64 of `user:secret`.
fn decode(auth: &str) -> Option<(String, String)> {
    let bytes = STANDARD.decode(auth.trim()).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let (user, secret) = text.split_once(':')?;

    Some((user.to_owned(), secret.to_owned()))
}

/// The login the program `docker-credential-<helper>` gives for `registry`.
fn helper_login(helper: &str, registry: &str) -> Option<(String, String)> {
    let server = if registry == DOCKER_HUB { "https://index.docker.io/v1/" } else { registry };
    let mut child = process::spawn(
        Command::new(format!("docker-credential-{helper}"))
            .arg("get")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .ok()?;
    child.stdin.take()?.write_all(server.as_bytes()).ok()?;
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let answer = serde_json::from_slice::<Value>(&output.stdout).ok()?;

    Some((answer.get("Username")?.as_str()?.to_owned(), answer.get("Secret")?.as_str()?.to_owned()))
}

/// A connection to registries.
pub struct Client {
    agent: ureq::Agent,
    config: DockerConfig,
    authorizations: HashMap<String, Option<String>>,
}

impl Client {
    #[must_use]
    pub fn new(config: DockerConfig) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();

        Self { agent, config, authorizations: HashMap::default() }
    }

    /// The manifest `reference` names.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the registry can't be reached, refuses the login, or has no such image.
    pub fn manifest(&mut self, reference: &Reference) -> Result<Manifest, String> {
        let url = self.url(reference, &format!("manifests/{}", reference.reference));
        let authorization = self.authorize(reference, false)?;
        let mut response = get(self.agent.get(&url).header("Accept", MANIFEST_TYPES), authorization)?;
        expect(&response, 200, reference, &format!("has no {reference}"))?;
        let media_type = header(&response, "content-type").split(';').next().unwrap_or_default().trim().to_owned();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_vec()
            .map_err(|error| format!("{} failed while it sent {reference}: {error}", reference.registry))?;

        Ok(Manifest { media_type, bytes })
    }

    /// Writes the blob `digest` of `reference`'s repository to `destination`, and checks its digest.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the blob can't be read, written or doesn't match its digest.
    pub fn download(&mut self, reference: &Reference, digest: &str, destination: &Path) -> Result<(), String> {
        let url = self.url(reference, &format!("blobs/{digest}"));
        let authorization = self.authorize(reference, false)?;
        let mut response = get(self.agent.get(&url), authorization)?;
        expect(&response, 200, reference, &format!("has no blob {digest}"))?;
        let mut file =
            File::create(destination).map_err(|error| format!("Failed to write {}: {error}", destination.display()))?;
        let mut reader = response.body_mut().as_reader();
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; 1 << 20];
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|error| format!("{} failed while it sent {digest}: {error}", reference.registry))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])
                .map_err(|error| format!("Failed to write {}: {error}", destination.display()))?;
        }
        let received = format!("sha256:{}", hex(&hasher.finalize()));
        if received != digest {
            return Err(format!("{} sent {received} for the blob {digest}.", reference.registry));
        }

        Ok(())
    }

    /// The bytes of the blob `digest` of `reference`'s repository, which is small, as an image's config is.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the blob can't be read.
    pub fn blob_bytes(&mut self, reference: &Reference, digest: &str) -> Result<Vec<u8>, String> {
        let url = self.url(reference, &format!("blobs/{digest}"));
        let authorization = self.authorize(reference, false)?;
        let mut response = get(self.agent.get(&url), authorization)?;
        expect(&response, 200, reference, &format!("has no blob {digest}"))?;

        response
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_vec()
            .map_err(|error| format!("{} failed while it sent {digest}: {error}", reference.registry))
    }

    /// Whether `reference`'s repository holds the blob `digest`.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the registry can't be reached or refuses the login.
    pub fn has_blob(&mut self, reference: &Reference, digest: &str) -> Result<bool, String> {
        let url = self.url(reference, &format!("blobs/{digest}"));
        let authorization = self.authorize(reference, true)?;
        let response = get(self.agent.head(&url), authorization)?;

        Ok(response.status().as_u16() == 200)
    }

    /// Makes the blob `digest` of the repository `from` a blob of `reference`'s, and tells whether the registry did.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the registry can't be reached or refuses the login.
    pub fn mount(&mut self, reference: &Reference, digest: &str, from: &Reference) -> Result<bool, String> {
        let url = self.url(reference, &format!("blobs/uploads/?mount={digest}&from={}", from.repository));
        let authorization = self.authorize(reference, true)?;
        let mut response = post(self.agent.post(&url), authorization)?;
        self.expect_push(&mut response, reference, &[201, 202])?;

        Ok(response.status().as_u16() == 201)
    }

    /// Uploads the file `path`, `size` bytes long, as the blob `digest` of `reference`'s repository.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the registry can't be reached, refuses the login or the blob, or the file can't
    /// be read.
    pub fn upload(&mut self, reference: &Reference, digest: &str, path: &Path, size: u64) -> Result<(), String> {
        let url = self.url(reference, "blobs/uploads/");
        let authorization = self.authorize(reference, true)?;
        let mut response = post(self.agent.post(&url), authorization.clone())?;
        self.expect_push(&mut response, reference, &[202])?;
        let location = header(&response, "location");
        let joiner = if location.contains('?') { '&' } else { '?' };
        let target =
            if location.starts_with("http") { location } else { format!("{}{location}", self.base(reference)) };
        let file = File::open(path).map_err(|error| format!("Failed to read {}: {error}", path.display()))?;
        let request = self
            .agent
            .put(&format!("{target}{joiner}digest={digest}"))
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", size.to_string());
        let request = with_authorization(request, authorization);
        let mut response = request.send(file).map_err(|error| format!("The registry can't be reached: {error}"))?;
        self.expect_push(&mut response, reference, &[201])
    }

    /// Puts the manifest `bytes` as `reference`'s tag or digest.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the registry can't be reached or refuses the login or the manifest.
    pub fn put_manifest(&mut self, reference: &Reference, media_type: &str, bytes: &[u8]) -> Result<(), String> {
        let url = self.url(reference, &format!("manifests/{}", reference.reference));
        let authorization = self.authorize(reference, true)?;
        let request = self.agent.put(&url).header("Content-Type", media_type);
        let request = with_authorization(request, authorization);
        let mut response = request.send(bytes).map_err(|error| format!("The registry can't be reached: {error}"))?;
        self.expect_push(&mut response, reference, &[201])
    }

    /// Refuses a push `response` whose status isn't `accepted`.
    fn expect_push(
        &self,
        response: &mut ureq::http::Response<ureq::Body>,
        reference: &Reference,
        accepted: &[u16],
    ) -> Result<(), String> {
        match response.status().as_u16() {
            found if accepted.contains(&found) => Ok(()),
            401 | 403 if self.config.login(&reference.registry).is_some() => Err(refused_login(reference, response)),
            401 | 403 => Err(no_login(&reference.registry)),
            other => Err(format!("{} answered {other} to the push of {reference}.", reference.registry)),
        }
    }

    fn base(&self, reference: &Reference) -> String {
        let host = if reference.registry == DOCKER_HUB { DOCKER_HUB_HOST } else { &reference.registry };
        let loopback = host.starts_with("localhost") || host.starts_with("127.") || host.starts_with("[::1]");

        format!("{}://{host}", if loopback { "http" } else { "https" })
    }

    fn url(&self, reference: &Reference, path: &str) -> String {
        format!("{}/v2/{}/{path}", self.base(reference), reference.repository)
    }

    /// The `Authorization` header the registry wants for `reference`'s repository, or none when it wants none.
    fn authorize(&mut self, reference: &Reference, push: bool) -> Result<Option<String>, String> {
        let key = format!("{}/{}/{push}", reference.registry, reference.repository);
        if let Some(known) = self.authorizations.get(&key) {
            return Ok(known.clone());
        }
        let probe = format!("{}/v2/", self.base(reference));
        let response = self
            .agent
            .get(&probe)
            .call()
            .map_err(|error| format!("{} can't be reached: {error}", reference.registry))?;
        let login = self.config.login(&reference.registry);
        let answer = if response.status().as_u16() == 401 {
            let challenge = header(&response, "www-authenticate");
            Some(self.answer(reference, &challenge, login, push)?)
        } else {
            None
        };
        self.authorizations.insert(key, answer.clone());

        Ok(answer)
    }

    fn answer(
        &self,
        reference: &Reference,
        challenge: &str,
        login: Option<(String, String)>,
        push: bool,
    ) -> Result<String, String> {
        let basic =
            login.as_ref().map(|(user, secret)| format!("Basic {}", STANDARD.encode(format!("{user}:{secret}"))));
        let Some(parameters) = challenge.strip_prefix("Bearer ").or_else(|| challenge.strip_prefix("bearer ")) else {
            return basic.ok_or_else(|| if push { no_login(&reference.registry) } else { refused_pull(reference) });
        };
        let fields = challenge_fields(parameters);
        let realm = fields.get("realm").ok_or_else(|| format!("{} gave no realm to log in at.", reference.registry))?;
        let actions = if push { "pull,push" } else { "pull" };
        let mut url = format!("{realm}?scope=repository:{}:{actions}", reference.repository);
        if let Some(service) = fields.get("service") {
            url.push_str(&format!("&service={service}"));
        }
        let mut request = self.agent.get(&url);
        if let Some(basic) = &basic {
            request = request.header("Authorization", basic.clone());
        }
        let mut response =
            request.call().map_err(|error| format!("{} can't be reached: {error}", reference.registry))?;
        if response.status().as_u16() != 200 {
            if !push {
                return Err(match response.status().as_u16() {
                    401 | 403 => refused_pull(reference),
                    other => format!("{} answered {other} for {reference}.", reference.registry),
                });
            }
            return Err(match basic {
                Some(_) => refused_login(reference, &mut response),
                None => no_login(&reference.registry),
            });
        }
        let answer = response
            .body_mut()
            .read_json::<Value>()
            .map_err(|error| format!("{} gave a token that can't be read: {error}", reference.registry))?;
        let token = answer
            .get("token")
            .or_else(|| answer.get("access_token"))
            .and_then(Value::as_str)
            .ok_or_else(|| no_login(&reference.registry))?;

        Ok(format!("Bearer {token}"))
    }
}

/// The refusal for a registry that wants a login `~/.docker/config.json` doesn't hold.
fn no_login(registry: &str) -> String {
    format!(
        "{registry} refused the push: no login for it. Run `docker login {registry}`, or set its credentials in \
         ~/.docker/config.json."
    )
}

/// The refusal of a pull the registry doesn't allow, which it answers for an image it doesn't hold too.
fn refused_pull(reference: &Reference) -> String {
    let registry = &reference.registry;
    let separator = if reference.reference.starts_with("sha256:") { '@' } else { ':' };

    format!(
        "{registry} refused the pull of {}{separator}{}: it doesn't exist, or it needs a login. For a private image, \
         run `docker login {registry}`.",
        reference.repository, reference.reference
    )
}

/// The refusal for a login the registry took and then refused, with the words it answered.
fn refused_login(reference: &Reference, response: &mut ureq::http::Response<ureq::Body>) -> String {
    let status = response.status();
    let words = response
        .body_mut()
        .read_json::<Value>()
        .ok()
        .and_then(|answer| answer.pointer("/errors/0/message")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| status.to_string());

    format!(
        "{} refused the push: this login may not write {}. It answered: {words}",
        reference.registry, reference.repository
    )
}

/// The `key="value"` pairs of a `Bearer` challenge.
fn challenge_fields(parameters: &str) -> HashMap<String, String> {
    parameters
        .split(',')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;

            Some((key.trim().to_owned(), value.trim().trim_matches('"').to_owned()))
        })
        .collect()
}

fn with_authorization<B>(request: ureq::RequestBuilder<B>, authorization: Option<String>) -> ureq::RequestBuilder<B> {
    match authorization {
        Some(value) => request.header("Authorization", value),
        None => request,
    }
}

fn get(
    request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    authorization: Option<String>,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    with_authorization(request, authorization).call().map_err(|error| format!("The registry can't be reached: {error}"))
}

fn post(
    request: ureq::RequestBuilder<ureq::typestate::WithBody>,
    authorization: Option<String>,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    with_authorization(request, authorization)
        .send_empty()
        .map_err(|error| format!("The registry can't be reached: {error}"))
}

fn header(response: &ureq::http::Response<ureq::Body>, name: &str) -> String {
    response.headers().get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned()
}

fn expect(
    response: &ureq::http::Response<ureq::Body>,
    status: u16,
    reference: &Reference,
    missing: &str,
) -> Result<(), String> {
    match response.status().as_u16() {
        found if found == status => Ok(()),
        401 | 403 => Err(refused_pull(reference)),
        404 => Err(format!("{} {missing}.", reference.registry)),
        other => Err(format!("{} answered {other} for {reference}.", reference.registry)),
    }
}

/// The lowercase hexadecimal digits of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    bytes.iter().fold(String::new(), |mut digits, byte| {
        let _ = write!(digits, "{byte:02x}");
        digits
    })
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::io::Write;

    use super::*;

    #[test]
    fn a_name_with_a_registry_a_port_a_tag_and_a_digest_parses() {
        let reference = Reference::parse("ghcr.io/acme/shop:1.4.0").unwrap();
        assert_eq!(
            (reference.registry.as_str(), reference.repository.as_str(), reference.reference.as_str()),
            ("ghcr.io", "acme/shop", "1.4.0")
        );
        let local = Reference::parse("localhost:5055/ika/base").unwrap();
        assert_eq!(
            (local.registry.as_str(), local.repository.as_str(), local.reference.as_str()),
            ("localhost:5055", "ika/base", "latest")
        );
        let hub = Reference::parse("ubuntu:24.04").unwrap();
        assert_eq!((hub.registry.as_str(), hub.repository.as_str()), ("docker.io", "library/ubuntu"));
        let pinned = Reference::parse("ghcr.io/acme/shop@sha256:abc").unwrap();
        assert_eq!(pinned.reference, "sha256:abc");
    }

    #[test]
    fn dockers_config_gives_the_login_it_holds() {
        let auth = STANDARD.encode("jordan:secret");
        let config = DockerConfig::from_json(format!(r#"{{"auths":{{"ghcr.io":{{"auth":"{auth}"}}}}}}"#).as_bytes());

        assert_eq!(config.login("ghcr.io"), Some(("jordan".to_owned(), "secret".to_owned())));
        assert_eq!(config.login("quay.io"), None);
    }

    fn registry_that_answers(probe: &'static str, upload: &'static str) -> String {
        registry_that_challenges(probe, "Basic", upload)
    }

    fn registry_that_challenges(probe: &'static str, scheme: &'static str, upload: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let realm = format!("http://{address}/token");
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0; 4096];
                let read = stream.read(&mut request).unwrap();
                let answer = if request[..read].starts_with(b"GET /v2/ ") { probe } else { upload };
                let body = r#"{"errors":[{"code":"DENIED","message":"permission_denied: no write"}]}"#;
                let head = format!(
                    "HTTP/1.1 {answer}\r\nWWW-Authenticate: {scheme} realm=\"{realm}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(format!("{head}{body}").as_bytes()).unwrap();
            }
        });

        address
    }

    fn refusal(address: &str, auth: Option<&str>) -> String {
        let config = match auth {
            Some(auth) => format!(r#"{{"auths":{{"{address}":{{"auth":"{auth}"}}}}}}"#),
            None => "{}".to_owned(),
        };
        let mut client = Client::new(DockerConfig::from_json(config.as_bytes()));
        let reference = Reference::parse(&format!("{address}/acme/shop")).unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();

        client.upload(&reference, "sha256:aa", file.path(), 0).unwrap_err()
    }

    fn pull_refusal(address: &str, auth: Option<&str>) -> String {
        let config = match auth {
            Some(auth) => format!(r#"{{"auths":{{"{address}":{{"auth":"{auth}"}}}}}}"#),
            None => "{}".to_owned(),
        };
        let mut client = Client::new(DockerConfig::from_json(config.as_bytes()));
        let reference = Reference::parse(&format!("{address}/acme/base:1.0")).unwrap();

        client.manifest(&reference).err().unwrap()
    }

    #[test]
    fn a_refused_pull_says_the_image_may_not_exist_at_the_token_url_and_at_the_manifest() {
        let auth = STANDARD.encode("u:p");
        for (probe, challenge, refused) in [
            ("401 Unauthorized", "Bearer", "403 Forbidden"),
            ("401 Unauthorized", "Bearer", "401 Unauthorized"),
            ("200 OK", "Basic", "403 Forbidden"),
            ("401 Unauthorized", "Basic", "401 Unauthorized"),
        ] {
            for login in [None, Some(auth.as_str())] {
                let address = registry_that_challenges(probe, challenge, refused);

                assert_eq!(
                    pull_refusal(&address, login),
                    format!(
                        "{address} refused the pull of acme/base:1.0: it doesn't exist, or it needs a login. For a private image, run `docker login {address}`."
                    )
                );
            }
        }
    }

    #[test]
    fn a_login_the_registry_refuses_says_it_may_not_write_and_what_the_registry_answered() {
        let auth = STANDARD.encode("u:p");
        for (probe, upload) in [("200 OK", "403 Forbidden"), ("401 Unauthorized", "401 Unauthorized")] {
            let address = registry_that_answers(probe, upload);

            assert_eq!(
                refusal(&address, Some(&auth)),
                format!(
                    "{address} refused the push: this login may not write acme/shop. It answered: permission_denied: no write"
                )
            );
        }
    }

    #[test]
    fn a_registry_that_wants_a_login_and_finds_none_says_to_log_in() {
        let address = registry_that_answers("401 Unauthorized", "401 Unauthorized");

        assert_eq!(refusal(&address, None), no_login(&address));
    }
}
