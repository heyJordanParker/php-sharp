//! One visitor of the app: the cookies, what its pages stored, and where it has been. Each test has its own.

use std::collections::HashMap;

use url::Url;

#[derive(Debug, Clone)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    /// Whether the domain's own hosts get it too.
    wide: bool,
    path: String,
    /// When it ends, in milliseconds.
    ends: Option<f64>,
    secure: bool,
    hidden: bool,
}

/// What a page stored under each name, in the order it came.
#[derive(Debug, Default, Clone)]
pub struct Stored(Vec<(String, String)>);

impl Stored {
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|(key, _)| key.as_str())
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        match self.0.iter_mut().find(|(name, _)| name == key) {
            Some((_, old)) => value.clone_into(old),
            None => self.0.push((key.to_owned(), value.to_owned())),
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.0.retain(|(name, _)| name != key);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// A place in the visitor's history. Two entries of one document differ by what a script pushed.
#[derive(Debug, Clone)]
pub struct Entry {
    pub url: String,
    pub state: Option<String>,
    pub document: u64,
    /// How far the page was scrolled when the visitor left it.
    pub scroll: (f64, f64),
}

#[derive(Debug, Default)]
pub struct Visitor {
    cookies: Vec<Cookie>,
    pub local: HashMap<String, Stored>,
    pub session: HashMap<String, Stored>,
    /// The records of each origin's databases.
    pub records: HashMap<String, HashMap<String, String>>,
    pub entries: Vec<Entry>,
    pub at: usize,
    documents: u64,
    pub clipboard: String,
}

fn is_host_of(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'))
}

impl Visitor {
    pub fn next_document(&mut self) -> u64 {
        self.documents += 1;
        self.documents
    }

    pub fn push(&mut self, entry: Entry, replace: bool) {
        if replace && !self.entries.is_empty() {
            self.entries[self.at] = entry;
            return;
        }
        self.entries.truncate(if self.entries.is_empty() { 0 } else { self.at + 1 });
        self.entries.push(entry);
        self.at = self.entries.len() - 1;
    }

    /// Notes how far the page was scrolled that the visitor leaves.
    pub fn keep_scroll(&mut self, scroll: (f64, f64)) {
        if let Some(entry) = self.entries.get_mut(self.at) {
            entry.scroll = scroll;
        }
    }

    pub fn entry(&self) -> Option<&Entry> {
        self.entries.get(self.at)
    }

    /// Where `by` steps lead, when there is such a place.
    pub fn step(&self, by: i32) -> Option<usize> {
        let to = i64::try_from(self.at).ok()? + i64::from(by);
        usize::try_from(to).ok().filter(|to| *to < self.entries.len())
    }

    /// Takes a `Set-Cookie` line of an answer, or one a script wrote.
    pub fn take_cookie(&mut self, line: &str, url: &Url, now: f64, by_script: bool) {
        let mut parts = line.split(';');
        let first = parts.next().unwrap_or_default();
        let (name, value) = first.split_once('=').unwrap_or(("", first));
        let host = url.host_str().unwrap_or_default().to_owned();
        let folder = url.path().rfind('/').filter(|at| *at > 0).map_or("/", |at| &url.path()[..at]);
        let mut cookie = Cookie {
            name: name.trim().to_owned(),
            value: value.trim().to_owned(),
            domain: host.clone(),
            wide: false,
            path: folder.to_owned(),
            ends: None,
            secure: false,
            hidden: false,
        };
        let mut lasts = None;
        for part in parts {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "path" if value.starts_with('/') => value.clone_into(&mut cookie.path),
                "domain" if !value.is_empty() => {
                    cookie.domain = value.trim_start_matches('.').to_ascii_lowercase();
                    cookie.wide = true;
                }
                "max-age" => lasts = value.parse::<f64>().ok(),
                "expires" => cookie.ends = date(value),
                "secure" => cookie.secure = true,
                "httponly" => cookie.hidden = true,
                _ => {}
            }
        }
        if !is_host_of(&host, &cookie.domain) || (by_script && cookie.hidden) {
            return;
        }
        if let Some(seconds) = lasts {
            cookie.ends = Some(now + seconds * 1000.0);
        }
        let same = |old: &Cookie| old.name == cookie.name && old.domain == cookie.domain && old.path == cookie.path;
        if by_script && self.cookies.iter().any(|old| same(old) && old.hidden) {
            return;
        }
        let place = self.cookies.iter().position(same);
        if cookie.ends.is_some_and(|ends| ends <= now) {
            if let Some(place) = place {
                self.cookies.remove(place);
            }
            return;
        }
        match place {
            Some(place) => self.cookies[place] = cookie,
            None => self.cookies.push(cookie),
        }
    }

    /// The `Cookie` header of a request, or what a script may read.
    pub fn cookies(&mut self, url: &Url, now: f64, by_script: bool) -> String {
        self.cookies.retain(|cookie| cookie.ends.is_none_or(|ends| ends > now));
        let host = url.host_str().unwrap_or_default();
        // The app of a test speaks plain HTTP on this machine, which browsers take as secure.
        let secure = url.scheme() == "https" || host == "localhost" || host == "127.0.0.1";
        let path = url.path();
        let mut found: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|cookie| {
                let at = cookie.path.trim_end_matches('/');
                (if cookie.wide { is_host_of(host, &cookie.domain) } else { host == cookie.domain })
                    && (path == cookie.path || path.strip_prefix(at).is_some_and(|rest| rest.starts_with('/')))
                    && (!cookie.secure || secure)
                    && !(by_script && cookie.hidden)
            })
            .collect();
        found.sort_by_key(|cookie| std::cmp::Reverse(cookie.path.len()));
        found
            .iter()
            .map(|cookie| if cookie.name.is_empty() { cookie.value.clone() } else { format!("{}={}", cookie.name, cookie.value) })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// An HTTP date, such as `Wed, 21 Oct 2015 07:28:00 GMT`, in milliseconds.
fn date(text: &str) -> Option<f64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (mut day, mut month, mut year, mut seconds) = (None, None, None, None);
    for word in text.split([' ', '-', ',']).filter(|word| !word.is_empty()) {
        if word.contains(':') {
            let mut parts = word.split(':').map(|part| part.parse::<i64>().ok());
            seconds = Some(parts.next()?? * 3600 + parts.next()?? * 60 + parts.next()??);
        } else if let Ok(number) = word.parse::<i64>() {
            if day.is_none() {
                day = Some(number);
            } else {
                year = Some(if number < 70 { number + 2000 } else if number < 100 { number + 1900 } else { number });
            }
        } else if let Some(at) = word.get(..3).and_then(|start| MONTHS.iter().position(|one| start.eq_ignore_ascii_case(one))) {
            month = Some(i64::try_from(at).ok()? + 1);
        }
    }
    let (day, month, year) = (day?, month?, year?);
    // Howard Hinnant's count of the days since 1970.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(((days * 86_400 + seconds?) * 1000) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str) -> Url {
        Url::parse(url).unwrap()
    }

    #[test]
    fn a_cookie_goes_to_its_path_until_it_ends() {
        let mut visitor = Visitor::default();
        visitor.take_cookie("session=1; Path=/; HttpOnly; Max-Age=10", &at("http://localhost/login"), 0.0, false);
        visitor.take_cookie("theme=dark; Path=/shop", &at("http://localhost/"), 0.0, false);
        assert_eq!(visitor.cookies(&at("http://localhost/shop/cart"), 0.0, false), "theme=dark; session=1");
        assert_eq!(visitor.cookies(&at("http://localhost/shopping"), 0.0, false), "session=1");
        assert_eq!(visitor.cookies(&at("http://localhost/shop"), 0.0, true), "theme=dark");
        assert_eq!(visitor.cookies(&at("http://localhost/"), 10_000.0, false), "");
    }

    #[test]
    fn a_date_of_http_is_read() {
        assert_eq!(date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1_445_412_480_000.0));
        assert_eq!(date("Thu, 01-Jan-1970 00:00:00 GMT"), Some(0.0));
    }

    #[test]
    fn going_somewhere_from_the_middle_forgets_what_was_ahead() {
        let mut visitor = Visitor::default();
        for (document, url) in ["/a", "/b", "/c"].into_iter().enumerate() {
            visitor.push(Entry { url: url.to_owned(), state: None, document: document as u64, scroll: (0.0, 0.0) }, false);
        }
        visitor.at = visitor.step(-2).unwrap();
        visitor.push(Entry { url: "/d".to_owned(), state: None, document: 9, scroll: (0.0, 0.0) }, false);
        let urls: Vec<_> = visitor.entries.iter().map(|entry| entry.url.as_str()).collect();
        assert_eq!(urls, ["/a", "/d"]);
        assert_eq!(visitor.step(1), None);
    }
}
