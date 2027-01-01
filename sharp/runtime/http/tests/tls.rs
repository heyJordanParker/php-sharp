//! TLS with authorities and a certificate of the call's own, over HTTP/1.1 and HTTP/2.

use std::io::Write;
use std::net::TcpStream;
use std::sync::Arc;

use rustls::DigitallySignedStruct;
use rustls::DistinguishedName;
use rustls::ServerConfig;
use rustls::ServerConnection;
use rustls::SignatureScheme;
use rustls::StreamOwned;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::PrivateKeyDer;
use rustls::pki_types::UnixTime;
use rustls::pki_types::pem::PemObject;
use rustls::server::danger::ClientCertVerified;
use rustls::server::danger::ClientCertVerifier;
use sharp_http::Call;
use sharp_http::Tls;

use crate::Must;
use crate::get;
use crate::refusal;
use crate::run;
use crate::server;
use crate::server::Request;
use crate::server::answer;
use crate::server::read_request;

/// The certificate sapi/http's tests serve too, for 127.0.0.1 and localhost until 2126, and its key.
const CERTIFICATE: &[u8] = include_bytes!("../../../../sapi/http/tests/fixtures/site.pem");
const KEY: &[u8] = include_bytes!("../../../../sapi/http/tests/fixtures/site.key");

/// Asks a client for a certificate, and takes any.
#[derive(Debug)]
struct AnyClient;

impl ClientCertVerifier for AnyClient {
    fn client_auth_mandatory(&self) -> bool {
        false
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes()
    }
}

pub fn config(protocol: &[u8]) -> Arc<ServerConfig> {
    let chain = CertificateDer::pem_slice_iter(CERTIFICATE).collect::<Result<_, _>>().must("the certificate");
    let key = PrivateKeyDer::from_pem_slice(KEY).must("its key");
    let mut config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .must("TLS 1.2 and 1.3")
        .with_client_cert_verifier(Arc::new(AnyClient))
        .with_single_cert(chain, key)
        .must("the certificate and its key");
    config.alpn_protocols = vec![protocol.to_vec()];

    Arc::new(config)
}

/// Serves HTTP/1.1 over TLS with what `body` gives for a request and whether its client showed a certificate.
pub fn serve(body: fn(&Request, bool) -> String) -> String {
    let config = config(b"http/1.1");

    server::serve(move |_, stream: TcpStream| {
        let connection = ServerConnection::new(Arc::clone(&config)).must("a TLS connection");
        let mut stream = StreamOwned::new(connection, stream);
        while let Some(request) = read_request(&mut stream) {
            let shown = stream.conn.peer_certificates().is_some();
            if stream.write_all(answer("200 OK", "", &body(&request, shown)).as_bytes()).is_err() {
                return;
            }
        }
    })
}

/// A call that trusts the test's certificate.
pub fn trusting(url: String) -> Call {
    Call { tls: Tls { roots: CERTIFICATE.to_vec(), ..Tls::default() }, ..get(url) }
}

#[test]
fn a_call_trusts_its_own_roots_beside_the_systems_and_shows_its_certificate() {
    let address = serve(|_, shown| format!("certificate {shown}"));
    run(async |client| {
        let url = format!("https://{address}/");
        let refused = refusal(client.send(get(url.clone())).await);
        assert!(refused.contains("certificate"), "{refused}");
        // The connection the first call opened shows no certificate, so the second takes none of it.
        let trusted = client.send(trusting(url.clone())).await.must("an answer");
        assert_eq!(trusted.body, b"certificate false".as_slice());
        let mut shown = trusting(url.clone());
        shown.tls.certificate = CERTIFICATE.to_vec();
        shown.tls.key = KEY.to_vec();
        assert_eq!(client.send(shown).await.must("an answer").body, b"certificate true".as_slice());
        // What one call trusts, no other does.
        refusal(client.send(get(url)).await);
    });
}

#[test]
fn a_setting_that_is_no_pem_is_refused_by_its_name() {
    run(async |client| {
        let refused = async |tls| {
            let call = Call { tls, ..get("https://127.0.0.1:1/".to_owned()) };
            refusal(client.send(call).await).replace("Http.send: https://127.0.0.1:1/ failed: ", "")
        };
        let text = b"tea".to_vec();
        let roots = refused(Tls { roots: text.clone(), ..Tls::default() }).await;
        assert_eq!(roots, "TlsOptions: `roots` holds no certificate in PEM");
        let key = refused(Tls { certificate: CERTIFICATE.to_vec(), key: text, ..Tls::default() }).await;
        assert!(key.starts_with("TlsOptions: `privateKey` holds no private key in PEM"), "{key}");
    });
}
