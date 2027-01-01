//! Lookups against name servers of these tests, which answer over UDP and TCP on a port of their own.

#![expect(clippy::big_endian_bytes, reason = "DNS over TCP writes its lengths big-endian")]

use std::fmt::Debug;
use std::io::Read;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::thread;
use std::time::Duration;

use hickory_resolver::proto::op::Message;
use hickory_resolver::proto::op::Query;
use hickory_resolver::proto::op::ResponseCode;
use hickory_resolver::proto::rr::Name;
use hickory_resolver::proto::rr::RData;
use hickory_resolver::proto::rr::Record;
use hickory_resolver::proto::rr::RecordType;
use hickory_resolver::proto::rr::rdata::A;
use hickory_resolver::proto::rr::rdata::AAAA;
use hickory_resolver::proto::rr::rdata::CNAME;
use hickory_resolver::proto::rr::rdata::MX;
use hickory_resolver::proto::rr::rdata::NS;
use hickory_resolver::proto::rr::rdata::SOA;
use hickory_resolver::proto::rr::rdata::TXT;

use sharp_runtime::dns::Failure;
use sharp_runtime::dns::Fields;
use sharp_runtime::dns::answer;
use sharp_runtime::dns::domain;
use sharp_runtime::dns::lookup;

/// What `result` holds, which `what` says it always does.
fn held<T, E>(result: Result<T, E>, what: &str) -> T
where
    E: Debug,
{
    result.unwrap_or_else(|error| panic!("not so: {what}: {error:?}"))
}

/// What a server sends back for a query.
enum Reply {
    Records(Vec<(Name, RData)>),
    Code(ResponseCode),
    /// Over UDP the answer is cut off, and over TCP it is whole.
    Cut(Vec<(Name, RData)>),
    Nothing,
}

/// A name server of one test, and the types it was asked for, each with how the query came.
struct Server {
    address: SocketAddr,
    asked: Arc<Mutex<Vec<(&'static str, RecordType)>>>,
}

impl Server {
    fn asked(&self) -> Vec<(&'static str, RecordType)> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Serves `reply` on one port over UDP and TCP until the test ends.
fn serve(reply: impl Fn(&Query) -> Reply + Send + Sync + 'static) -> Server {
    let (udp, tcp) = loop {
        let udp = held(UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)), "a port is free");
        // Another program may hold the same port over TCP.
        if let Ok(tcp) = TcpListener::bind(held(udp.local_addr(), "the socket is bound")) {
            break (udp, tcp);
        }
    };
    let address = held(udp.local_addr(), "the socket is bound");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let reply = Arc::new(reply);

    let (over_udp, kept) = (Arc::clone(&reply), Arc::clone(&asked));
    thread::spawn(move || {
        let mut bytes = [0; 4096];
        while let Ok((length, client)) = udp.recv_from(&mut bytes) {
            if let Some(answer) = answered(&bytes[..length], "udp", &*over_udp, &kept) {
                let _ = udp.send_to(&answer, client);
            }
        }
    });
    let kept = Arc::clone(&asked);
    thread::spawn(move || {
        while let Ok((mut client, _)) = tcp.accept() {
            let mut length = [0; 2];
            while client.read_exact(&mut length).is_ok() {
                let mut query = vec![0; usize::from(u16::from_be_bytes(length))];
                if client.read_exact(&mut query).is_err() {
                    break;
                }
                if let Some(answer) = answered(&query, "tcp", &*reply, &kept) {
                    let length = held(u16::try_from(answer.len()), "the answer fits a message");
                    let _ = client.write_all(&[&length.to_be_bytes(), &*answer].concat());
                }
            }
        }
    });

    Server { address, asked }
}

fn answered(
    query: &[u8],
    way: &'static str,
    reply: &dyn Fn(&Query) -> Reply,
    asked: &Mutex<Vec<(&'static str, RecordType)>>,
) -> Option<Vec<u8>> {
    let query = held(Message::from_vec(query), "the resolver sends a DNS message");
    let question = held(query.queries.first().ok_or(()), "the query asks for a record").clone();
    asked.lock().unwrap_or_else(PoisonError::into_inner).push((way, question.query_type()));
    let mut message = Message::response(query.metadata.id, query.metadata.op_code);
    let records = match reply(&question) {
        Reply::Records(records) => records,
        Reply::Code(code) => {
            message.metadata.response_code = code;
            Vec::new()
        }
        Reply::Cut(_) if way == "udp" => {
            message.metadata.truncation = true;
            Vec::new()
        }
        Reply::Cut(records) => records,
        Reply::Nothing => return None,
    };
    message.add_query(question);
    message.add_answers(records.into_iter().map(|(name, data)| Record::from_rdata(name, 60, data)));

    Some(held(message.to_vec(), "the answer is a DNS message"))
}

fn name(text: &str) -> Name {
    domain(text).unwrap_or_else(|| panic!("{text} is a domain name"))
}

fn run<T>(work: impl Future<Output = T>) -> T {
    held(tokio::runtime::Builder::new_current_thread().enable_all().build(), "the loop starts").block_on(work)
}

/// What the servers say within two seconds, as text.
fn found(host: &str, kind: RecordType, servers: &[&Server]) -> Result<Vec<Vec<String>>, Failure> {
    let servers: Vec<SocketAddr> = servers.iter().map(|server| server.address).collect();
    let text = |fields: Fields| fields.into_iter().map(|field| held(String::from_utf8(field), "a field is text"));

    run(lookup(name(host), kind, &servers, Some(Duration::from_secs(2))))
        .map(|records| records.into_iter().map(|fields| text(fields).collect()).collect())
}

/// A server that has `data` for every name.
fn holding(data: impl Fn() -> Vec<RData> + Send + Sync + 'static) -> Server {
    serve(move |query| Reply::Records(data().into_iter().map(|data| (query.name().clone(), data)).collect()))
}

/// A `TXT` record sent in `parts`.
fn text(parts: &[Vec<u8>]) -> RData {
    RData::TXT(held(TXT::try_new(parts.iter().cloned()), "each part fits a record"))
}

#[test]
fn each_type_gives_its_fields() {
    let addresses = holding(|| vec![RData::A(A::new(192, 0, 2, 1)), RData::A(A::new(192, 0, 2, 2))]);
    assert_eq!(
        found("shop.test", RecordType::A, &[&addresses]),
        Ok(vec![vec!["192.0.2.1".to_owned()], vec!["192.0.2.2".to_owned()]]),
    );

    let addresses = holding(|| vec![RData::AAAA(AAAA::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1))]);
    assert_eq!(found("shop.test", RecordType::AAAA, &[&addresses]), Ok(vec![vec!["2001:db8::1".to_owned()]]));

    let alias = holding(|| vec![RData::CNAME(CNAME(name("edge.host.test")))]);
    assert_eq!(found("shop.test", RecordType::CNAME, &[&alias]), Ok(vec![vec!["edge.host.test".to_owned()]]));

    let servers = holding(|| vec![RData::NS(NS(name("ns1.host.test"))), RData::NS(NS(name("ns2.host.test")))]);
    assert_eq!(
        found("shop.test", RecordType::NS, &[&servers]),
        Ok(vec![vec!["ns1.host.test".to_owned()], vec!["ns2.host.test".to_owned()]]),
    );

    let mail = holding(|| vec![RData::MX(MX::new(10, name("mail.host.test")))]);
    assert_eq!(
        found("shop.test", RecordType::MX, &[&mail]),
        Ok(vec![vec!["10".to_owned(), "mail.host.test".to_owned()]]),
    );

    let zone = holding(|| {
        let (primary, mailbox) = (name("ns1.host.test"), name("admin.host.test"));
        vec![RData::SOA(SOA::new(primary, mailbox, u32::MAX, 7200, 900, 1_209_600, 300))]
    });
    let fields = ["ns1.host.test", "admin.host.test", "4294967295", "7200", "900", "1209600", "300"];
    assert_eq!(found("shop.test", RecordType::SOA, &[&zone]), Ok(vec![fields.map(str::to_owned).to_vec()]));
}

#[test]
fn a_text_is_its_parts_joined() {
    let long = "k".repeat(255);
    let parts = [long.clone().into_bytes(), "=end: \"é\"\n".as_bytes().to_vec()];
    let server = holding(move || vec![text(&parts), text(&[b"\xff".to_vec()])]);

    assert_eq!(
        found("_verify.shop.test", RecordType::TXT, &[&server]),
        Ok(vec![vec![format!("{long}=end: \"é\"\n")], vec!["\u{fffd}".to_owned()]]),
    );
}

#[test]
fn a_mail_domain_that_takes_no_mail_names_the_root() {
    let server = holding(|| vec![RData::MX(MX::new(0, Name::root()))]);

    assert_eq!(found("shop.test", RecordType::MX, &[&server]), Ok(vec![vec!["0".to_owned(), ".".to_owned()]]));
}

#[test]
fn an_alias_is_followed_to_its_addresses() {
    let server = serve(|query| {
        let edge = name("edge.host.test");
        let alias = (query.name().clone(), RData::CNAME(CNAME(edge.clone())));

        Reply::Records(vec![alias, (edge, RData::A(A::new(192, 0, 2, 7)))])
    });

    assert_eq!(found("shop.test", RecordType::A, &[&server]), Ok(vec![vec!["192.0.2.7".to_owned()]]));
}

#[test]
fn only_the_named_servers_are_asked() {
    let first = holding(|| vec![text(&[b"first".to_vec()])]);
    let second = holding(|| vec![text(&[b"second".to_vec()])]);

    assert_eq!(found("shop.test", RecordType::TXT, &[&second]), Ok(vec![vec!["second".to_owned()]]));
    assert_eq!(second.asked(), [("udp", RecordType::TXT)]);
    assert_eq!(first.asked(), []);

    // Nothing is kept, so a record that changed is seen at once.
    assert_eq!(found("shop.test", RecordType::TXT, &[&second]), Ok(vec![vec!["second".to_owned()]]));
    assert_eq!(second.asked().len(), 2);
}

#[test]
fn a_server_that_fails_leaves_the_answer_to_the_next() {
    let broken = serve(|_| Reply::Code(ResponseCode::ServFail));
    let sound = holding(|| vec![RData::A(A::new(192, 0, 2, 1))]);

    assert_eq!(found("shop.test", RecordType::A, &[&broken, &sound]), Ok(vec![vec!["192.0.2.1".to_owned()]]));
}

#[test]
fn an_answer_cut_off_over_udp_comes_whole_over_tcp() {
    let server = serve(|query| {
        let texts = (0..40).map(|number| text(&[format!("{number} {}", "x".repeat(200)).into_bytes()]));

        Reply::Cut(texts.map(|text| (query.name().clone(), text)).collect())
    });

    assert_eq!(found("shop.test", RecordType::TXT, &[&server]).map(|records| records.len()), Ok(40));
    assert_eq!(server.asked(), [("udp", RecordType::TXT), ("tcp", RecordType::TXT)]);
}

#[test]
fn a_name_without_the_record_is_not_found() {
    let missing = serve(|_| Reply::Code(ResponseCode::NXDomain));
    assert_eq!(found("gone.test", RecordType::A, &[&missing]), Err(Failure::NotFound));

    let empty = serve(|_| Reply::Records(Vec::new()));
    assert_eq!(found("shop.test", RecordType::MX, &[&empty]), Err(Failure::NotFound));

    // The answer to another type is no answer to this one.
    let other = holding(|| vec![RData::A(A::new(192, 0, 2, 1))]);
    assert_eq!(found("shop.test", RecordType::MX, &[&other]), Err(Failure::NotFound));
}

#[test]
fn a_server_that_refuses_or_fails_is_a_server_failure() {
    let refusing = serve(|_| Reply::Code(ResponseCode::Refused));
    assert_eq!(found("shop.test", RecordType::A, &[&refusing]), Err(Failure::ServerFailure));

    let failing = serve(|_| Reply::Code(ResponseCode::ServFail));
    assert_eq!(found("shop.test", RecordType::A, &[&failing]), Err(Failure::ServerFailure));
}

#[test]
fn a_lookup_ends_at_its_limit() {
    let silent = serve(|_| Reply::Nothing);

    // Without the limit, the lookup would ask again for 15 seconds.
    let servers = [silent.address];
    let asked = lookup(name("shop.test"), RecordType::A, &servers, Some(Duration::from_millis(50)));
    let ended = run(async { tokio::time::timeout(Duration::from_secs(5), asked).await });

    assert_eq!(ended.ok(), Some(Err(Failure::Timeout)));
    assert!(!silent.asked().is_empty());
}

#[test]
fn a_domain_name_has_labels_of_visible_ascii() {
    let longest = format!("{}.test", "a".repeat(63));
    for text in ["shop.test", "shop.test.", "_dmarc.shop.test", "*.shop.test", "localhost", longest.as_str()] {
        assert!(domain(text).is_some_and(|name| name.is_fqdn()), "{text}");
    }

    let (label, whole) = (format!("{}.test", "a".repeat(64)), vec!["a".repeat(60); 5].join("."));
    for text in ["", ".", "shop..test", ".shop.test", "a shop.test", "shop.test\n", "shöp.test", &label, &whole] {
        assert_eq!(domain(text), None, "{text}");
    }
}

#[test]
fn a_request_reads_its_type_its_limit_its_servers_and_its_name() {
    // A name under `.invalid` exists on no server, so none is asked.
    let request = |text: &str| held(String::from_utf8(run(answer(text.as_bytes()))), "the answer is text");

    assert_eq!(request("dns\nA\n2000\n192.0.2.1\nlocalhost"), "+9:127.0.0.1");
    assert_eq!(request("dns\nAAAA\n\n192.0.2.1,2001:db8::1\nlocalhost"), "+3:::1");
    assert_eq!(request("dns\nTXT\n2000\n\nshop.invalid"), "-NotFound");
    assert_eq!(request("dns\nTXT\n2000\n\nshop.test\nA"), "!");
    assert_eq!(request("dns\nTXT\n2000\n\n"), "!");
}
