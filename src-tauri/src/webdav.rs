//! A small loopback WebDAV server that exposes a T-Drive to rclone.
//!
//! T-Drive is not an rclone backend, so the app serves its tree over
//! `127.0.0.1` WebDAV and mounts that with the bundled rclone. Listings come
//! straight from SQLite and downloads spool to disk, so nothing large is kept
//! in memory.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

use crate::error::{AppError, Result};
use crate::tdrive;

static TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct Setup {
    pub port: u16,
    pub user: String,
    pub pass: String,
    pub index_path: PathBuf,
    pub cache_dir: PathBuf,
    pub config: tdrive::Config,
}

pub struct Bridge {
    pub port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Bridge {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start(setup: Setup) -> Result<Bridge> {
    let listener = TcpListener::bind(("127.0.0.1", setup.port))
        .map_err(|_| AppError::from("The T-Drive bridge port is already in use."))?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let port = setup.port;
    // The pinned manifest is refreshed at most once a minute, so copying a
    // folder of files does not post one manifest message per file.
    let sync_mark = Arc::new(Mutex::new(
        Instant::now() - Duration::from_secs(120),
    ));

    let handle = thread::Builder::new()
        .name("tdrive-webdav".into())
        .spawn(move || loop {
            if flag.load(Ordering::Relaxed) {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let worker = setup.clone();
                    let mark = sync_mark.clone();
                    let _ = thread::Builder::new()
                        .name("tdrive-webdav-request".into())
                        .spawn(move || serve(stream, worker, mark));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(40));
                }
                Err(_) => break,
            }
        })
        .map_err(|_| AppError::from("Could not start the T-Drive bridge."))?;

    Ok(Bridge {
        port,
        stop,
        handle: Some(handle),
    })
}

fn serve(mut stream: TcpStream, setup: Setup, sync_mark: Arc<Mutex<Instant>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(300)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(300)));
    let Ok(copy) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(copy);
    let Some((method, target, headers)) = read_head(&mut reader) else {
        return;
    };

    if !authorized(&headers, &setup) {
        respond(
            &mut stream,
            "401 Unauthorized",
            &[("WWW-Authenticate".into(), "Basic realm=\"T-Drive\"".into())],
            b"",
        );
        return;
    }

    let path = clean_path(&target_path(&target));
    let index = match tdrive::Index::open(&setup.index_path) {
        Ok(index) => index,
        Err(error) => {
            fail(&mut stream, &error);
            return;
        }
    };

    let result = dispatch(
        &mut stream,
        &mut reader,
        &setup,
        &index,
        &method,
        &path,
        &headers,
        &sync_mark,
    );
    if let Err(error) = result {
        fail(&mut stream, &error);
    }
}

type Headers = Vec<(String, String)>;

fn read_head(reader: &mut BufReader<TcpStream>) -> Option<(String, String, Headers)> {
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut words = line.split_whitespace();
    let method = words.next()?.to_ascii_uppercase();
    let target = words.next()?.to_string();

    let mut headers = Headers::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
        if headers.len() > 100 {
            return None;
        }
    }
    Some((method, target, headers))
}

fn header<'a>(headers: &'a Headers, name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn authorized(headers: &Headers, setup: &Setup) -> bool {
    let expected = format!(
        "Basic {}",
        STANDARD.encode(format!("{}:{}", setup.user, setup.pass))
    );
    header(headers, "authorization") == Some(expected.as_str())
}

fn target_path(target: &str) -> String {
    let trimmed = target.split('?').next().unwrap_or(target);
    let absolute = if let Some(rest) = trimmed.strip_prefix("http://") {
        rest.find('/').map(|at| &rest[at..]).unwrap_or("/")
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        rest.find('/').map(|at| &rest[at..]).unwrap_or("/")
    } else {
        trimmed
    };
    absolute.to_string()
}

fn clean_path(input: &str) -> String {
    let decoded = percent_decode(input);
    let mut parts: Vec<String> = Vec::new();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name.to_lowercase()),
        }
    }
    parts.join("/")
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            let high = (bytes[at + 1] as char).to_digit(16);
            let low = (bytes[at + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                at += 3;
                continue;
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn encode_path(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn dispatch(
    stream: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    setup: &Setup,
    index: &tdrive::Index,
    method: &str,
    path: &str,
    headers: &Headers,
    sync_mark: &Mutex<Instant>,
) -> Result<()> {
    match method {
        "OPTIONS" => {
            respond(
                stream,
                "200 OK",
                &[
                    ("DAV".into(), "1".into()),
                    ("MS-Author-Via".into(), "DAV".into()),
                    (
                        "Allow".into(),
                        "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, MKCOL, MOVE".into(),
                    ),
                ],
                b"",
            );
            Ok(())
        }
        "PROPFIND" => propfind(stream, setup, index, path, headers),
        "GET" | "HEAD" => {
            let head = method == "HEAD";
            download(stream, setup, index, path, headers, head)
        }
        "PUT" => upload(stream, reader, setup, index, path, headers, sync_mark),
        "MKCOL" => mkcol(stream, setup, index, path, sync_mark),
        "DELETE" => remove(stream, setup, index, path, sync_mark),
        "MOVE" => move_entry(stream, setup, index, path, headers, sync_mark),
        "PROPPATCH" => {
            respond(stream, "200 OK", &[], b"");
            Ok(())
        }
        _ => {
            respond(
                stream,
                "405 Method Not Allowed",
                &[(
                    "Allow".into(),
                    "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, MKCOL, MOVE".into(),
                )],
                b"",
            );
            Ok(())
        }
    }
}

struct Entry {
    path: String,
    is_dir: bool,
    size: u64,
    mtime: u64,
}

impl Entry {
    fn from_record(record: &tdrive::Record) -> Entry {
        Entry {
            path: record.path.clone(),
            is_dir: record.flags & tdrive::FLAG_KEEP != 0,
            size: record.size,
            mtime: record.mtime,
        }
    }

    fn folder(path: &str) -> Entry {
        Entry {
            path: path.to_string(),
            is_dir: true,
            size: 0,
            mtime: 0,
        }
    }

    fn href(&self) -> String {
        let mut href = format!("/{}", encode_path(&self.path));
        if self.is_dir && !href.ends_with('/') {
            href.push('/');
        }
        href
    }

    fn xml(&self) -> String {
        let name = if self.path.is_empty() {
            "/".to_string()
        } else {
            tdrive::file_name(&self.path).to_string()
        };
        let mut xml = format!(
            "<D:response><D:href>{}</D:href><D:propstat><D:prop>\
             <D:displayname>{}</D:displayname>",
            self.href(),
            xml_escape(&name)
        );
        if self.is_dir {
            xml.push_str("<D:resourcetype><D:collection/></D:resourcetype>");
        } else {
            xml.push_str(&format!(
                "<D:resourcetype/><D:getcontentlength>{}</D:getcontentlength>\
                 <D:getcontenttype>application/octet-stream</D:getcontenttype>\
                 <D:getetag>\"{}-{}\"</D:getetag>",
                self.size, self.size, self.mtime
            ));
        }
        xml.push_str(&format!(
            "<D:getlastmodified>{}</D:getlastmodified>\
             </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
            http_date(self.mtime)
        ));
        xml
    }
}

fn propfind(
    stream: &mut TcpStream,
    setup: &Setup,
    index: &tdrive::Index,
    path: &str,
    headers: &Headers,
) -> Result<()> {
    let record = index.get(path)?;
    let children = index.children(path)?;
    let depth_one = header(headers, "depth") != Some("0");

    let mut entries = Vec::new();
    if let Some(record) = record.filter(|record| record.flags & tdrive::FLAG_KEEP == 0) {
        entries.push(Entry::from_record(&record));
    } else if path.is_empty() || !children.is_empty() {
        entries.push(Entry::folder(path));
        if depth_one {
            entries.extend(children.iter().map(Entry::from_record));
        }
    } else {
        respond(stream, "404 Not Found", &[], b"");
        return Ok(());
    }

    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <D:multistatus xmlns:D=\"DAV:\">",
    );
    for entry in &entries {
        xml.push_str(&entry.xml());
    }
    xml.push_str("</D:multistatus>");

    respond(
        stream,
        "207 Multi-Status",
        &[("Content-Type".into(), "application/xml; charset=utf-8".into())],
        xml.as_bytes(),
    );
    let _ = setup;
    Ok(())
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn http_date(epoch: u64) -> String {
    let seconds = if epoch == 0 {
        now()
    } else {
        epoch
    };
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    let weekday = (days + 4).rem_euclid(7) as usize;
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        WEEKDAYS[weekday],
        day,
        MONTHS[(month - 1) as usize],
        year,
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn temp_path(setup: &Setup, tag: &str) -> PathBuf {
    let serial = TEMP.fetch_add(1, Ordering::Relaxed);
    setup.cache_dir.join(format!(
        "webdav-{tag}-{}-{serial}.part",
        std::process::id()
    ))
}

/// Refreshes the pinned manifest at most once a minute; unmount does a final
/// sync so a batch of writes ends up in the manifest.
fn sync_later(index: &tdrive::Index, client: &tdrive::Client, mark: &Mutex<Instant>) {
    let mut last = mark.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if last.elapsed() < Duration::from_secs(60) {
        return;
    }
    let _ = tdrive::sync_manifest(index, client);
    *last = Instant::now();
}

fn download(
    stream: &mut TcpStream,
    setup: &Setup,
    index: &tdrive::Index,
    path: &str,
    headers: &Headers,
    head: bool,
) -> Result<()> {
    let record = match index.get(path)? {
        Some(record) if record.flags & tdrive::FLAG_KEEP == 0 => record,
        _ => {
            respond(stream, "404 Not Found", &[], b"");
            return Ok(());
        }
    };
    if head {
        let entry = Entry::from_record(&record);
        write_head(
            stream,
            "200 OK",
            &[
                ("Content-Type".into(), "application/octet-stream".into()),
                ("Accept-Ranges".into(), "bytes".into()),
                (
                    "ETag".into(),
                    format!("\"{}-{}\"", entry.size, entry.mtime),
                ),
            ],
            record.size,
        );
        return Ok(());
    }

    let client = match tdrive::Client::new(setup.config.clone()) {
        Ok(client) => client,
        Err(error) => {
            fail(stream, &error);
            return Ok(());
        }
    };
    let key = match tdrive::cipher(&setup.config.key) {
        Ok(key) => key,
        Err(error) => {
            fail(stream, &error);
            return Ok(());
        }
    };

    let temporary = temp_path(setup, "get");
    let result = tdrive::download(index, &client, &key, path, &temporary);
    let result = result.and_then(|()| {
        let entry = Entry::from_record(&record);
        send_file(stream, &temporary, &entry, headers, false);
        Ok(())
    });
    let _ = std::fs::remove_file(&temporary);
    result
}

fn send_file(
    stream: &mut TcpStream,
    file_path: &Path,
    entry: &Entry,
    headers: &Headers,
    head: bool,
) {
    let Ok(mut file) = std::fs::File::open(file_path) else {
        respond(stream, "500 Internal Server Error", &[], b"");
        return;
    };
    let size = file.metadata().map(|meta| meta.len()).unwrap_or(entry.size);
    let range = header(headers, "range").and_then(|value| byte_range(value, size));
    let (status, start, length) = match range {
        Some((start, end)) => ("206 Partial Content", start, end - start + 1),
        None => ("200 OK", 0, size),
    };

    let mut extra = vec![
        ("Content-Type".to_string(), "application/octet-stream".to_string()),
        ("Accept-Ranges".to_string(), "bytes".to_string()),
        (
            "ETag".to_string(),
            format!("\"{}-{}\"", entry.size, entry.mtime),
        ),
    ];
    if range.is_some() {
        extra.push((
            "Content-Range".to_string(),
            format!("bytes {}-{}/{}", start, start + length - 1, size),
        ));
    }
    write_head(stream, status, &extra, length);
    if head {
        return;
    }
    let _ = file.seek(SeekFrom::Start(start));
    let _ = std::io::copy(&mut file.take(length), stream);
}

fn byte_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    let start: u64 = start.parse().ok()?;
    if start >= size {
        return None;
    }
    let end = if end.is_empty() {
        size - 1
    } else {
        end.parse::<u64>().ok()?.min(size - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn upload(
    stream: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    setup: &Setup,
    index: &tdrive::Index,
    path: &str,
    headers: &Headers,
    sync_mark: &Mutex<Instant>,
) -> Result<()> {
    if path.is_empty() {
        respond(stream, "405 Method Not Allowed", &[], b"");
        return Ok(());
    }
    let temporary = temp_path(setup, "put");
    let spooled = spool(reader, headers, &temporary);
    let result = match spooled {
        Ok(()) => (|| -> Result<()> {
            let mut source = std::fs::File::open(&temporary)?;
            let size = source.metadata()?.len();
            let client = tdrive::Client::new(setup.config.clone())?;
            let key = tdrive::cipher(&setup.config.key)?;
            tdrive::upload_stream(index, &client, &key, path, &mut source, size, now(), true)?;
            // A failed manifest refresh must not fail the write: the index is
            // already correct and the next sync repairs the pinned copy.
            sync_later(index, &client, sync_mark);
            respond(stream, "201 Created", &[], b"");
            Ok(())
        })(),
        Err(status) => {
            respond(stream, status, &[], b"");
            Ok(())
        }
    };
    let _ = std::fs::remove_file(&temporary);
    result
}

fn spool(
    reader: &mut BufReader<TcpStream>,
    headers: &Headers,
    destination: &Path,
) -> std::result::Result<(), &'static str> {
    let mut file = std::fs::File::create(destination).map_err(|_| "500 Internal Server Error")?;
    let chunked = header(headers, "transfer-encoding")
        .map(|value| value.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);

    if chunked {
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                return Err("400 Bad Request");
            }
            let size = usize::from_str_radix(line.trim(), 16).map_err(|_| "400 Bad Request")?;
            if size == 0 {
                loop {
                    let mut trailer = String::new();
                    if reader.read_line(&mut trailer).is_err() || trailer.trim().is_empty() {
                        break;
                    }
                }
                break;
            }
            let mut limited = reader.by_ref().take(size as u64);
            if std::io::copy(&mut limited, &mut file).is_err() {
                return Err("400 Bad Request");
            }
            let mut crlf = [0u8; 2];
            if reader.read_exact(&mut crlf).is_err() {
                return Err("400 Bad Request");
            }
        }
    } else {
        let length = header(headers, "content-length")
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or("411 Length Required")?;
        if std::io::copy(&mut reader.by_ref().take(length), &mut file).is_err() {
            return Err("400 Bad Request");
        }
    }
    file.sync_all().map_err(|_| "500 Internal Server Error")?;
    Ok(())
}

fn mkcol(
    stream: &mut TcpStream,
    setup: &Setup,
    index: &tdrive::Index,
    path: &str,
    sync_mark: &Mutex<Instant>,
) -> Result<()> {
    if path.is_empty() {
        respond(stream, "405 Method Not Allowed", &[], b"");
        return Ok(());
    }
    let name = tdrive::file_name(path);
    let marker = format!("{path}/{name}.keep");
    if index.get(path)?.is_some()
        || index.get(&marker)?.is_some()
        || !index.children(path)?.is_empty()
    {
        respond(stream, "405 Method Not Allowed", &[], b"");
        return Ok(());
    }
    index.insert(&tdrive::Record {
        path: marker,
        flags: tdrive::FLAG_KEEP,
        size: 0,
        mtime: now(),
        chunks: Vec::new(),
    })?;
    let client = tdrive::Client::new(setup.config.clone())?;
    sync_later(index, &client, sync_mark);
    respond(stream, "201 Created", &[], b"");
    Ok(())
}

fn remove(
    stream: &mut TcpStream,
    setup: &Setup,
    index: &tdrive::Index,
    path: &str,
    sync_mark: &Mutex<Instant>,
) -> Result<()> {
    if path.is_empty() {
        respond(stream, "405 Method Not Allowed", &[], b"");
        return Ok(());
    }
    let record = index.get(path)?;
    let children = index.children(path)?;
    if record.is_none() && children.is_empty() {
        respond(stream, "404 Not Found", &[], b"");
        return Ok(());
    }
    let client = tdrive::Client::new(setup.config.clone())?;
    match record {
        Some(record) if record.flags & tdrive::FLAG_KEEP == 0 => {
            tdrive::delete_file(index, &client, path)?;
        }
        _ => {
            tdrive::delete_folder(index, &client, path)?;
            index.remove(path)?;
        }
    }
    sync_later(index, &client, sync_mark);
    respond(stream, "204 No Content", &[], b"");
    Ok(())
}

fn move_entry(
    stream: &mut TcpStream,
    setup: &Setup,
    index: &tdrive::Index,
    path: &str,
    headers: &Headers,
    sync_mark: &Mutex<Instant>,
) -> Result<()> {
    let Some(destination) = header(headers, "destination").map(|value| {
        clean_path(&target_path(value))
    }) else {
        respond(stream, "400 Bad Request", &[], b"");
        return Ok(());
    };
    if destination.is_empty() || destination == path {
        respond(stream, "400 Bad Request", &[], b"");
        return Ok(());
    }

    let record = match index.get(path)? {
        Some(record) if record.flags & tdrive::FLAG_KEEP == 0 => record,
        _ => {
            respond(stream, "405 Method Not Allowed", &[], b"");
            return Ok(());
        }
    };
    let exists = index.get(&destination)?.is_some()
        || !index.children(&destination)?.is_empty();
    let overwrite = header(headers, "overwrite").unwrap_or("T");
    if exists && !overwrite.eq_ignore_ascii_case("T") {
        respond(stream, "412 Precondition Failed", &[], b"");
        return Ok(());
    }

    let temporary = temp_path(setup, "move");
    let result = (|| -> Result<()> {
        let client = tdrive::Client::new(setup.config.clone())?;
        let key = tdrive::cipher(&setup.config.key)?;
        tdrive::download(index, &client, &key, path, &temporary)?;
        let mut source = std::fs::File::open(&temporary)?;
        let size = source.metadata()?.len();
        tdrive::upload_stream(
            index,
            &client,
            &key,
            &destination,
            &mut source,
            size,
            record.mtime,
            true,
        )?;
        tdrive::delete_file(index, &client, path)?;
        sync_later(index, &client, sync_mark);
        Ok(())
    })();
    let _ = std::fs::remove_file(&temporary);
    result?;
    respond(stream, "201 Created", &[], b"");
    Ok(())
}

fn write_head(stream: &mut TcpStream, status: &str, headers: &[(String, String)], length: u64) {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {length}\r\n"
    );
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
}

fn respond(stream: &mut TcpStream, status: &str, headers: &[(String, String)], body: &[u8]) {
    write_head(stream, status, headers, body.len() as u64);
    let _ = stream.write_all(body);
}

fn fail(stream: &mut TcpStream, error: &AppError) {
    let lower = error.0.to_ascii_lowercase();
    if lower.contains("no longer exists") || lower.contains("removed in telegram") {
        respond(stream, "404 Not Found", &[], error.0.as_bytes());
    } else {
        respond(stream, "500 Internal Server Error", &[], error.0.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_cleaned_and_decoded() {
        assert_eq!(clean_path("/A%20B/C/"), "a b/c");
        assert_eq!(clean_path("/a/../b"), "b");
        assert_eq!(clean_path("/"), "");
    }

    #[test]
    fn byte_ranges_are_bounded() {
        assert_eq!(byte_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(byte_range("bytes=90-", 100), Some((90, 99)));
        assert_eq!(byte_range("bytes=200-", 100), None);
        assert_eq!(byte_range("bytes=9-0", 100), None);
    }

    #[test]
    fn http_dates_use_the_unix_epoch() {
        assert_eq!(http_date(86_400), "Fri, 02 Jan 1970 00:00:00 GMT");
    }

    #[test]
    fn propfind_requires_auth_and_answers_the_root() {
        let dir = std::env::temp_dir().join(format!(
            "localdrive-webdav-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let index_path = dir.join("index.sqlite");
        drop(tdrive::Index::open(&index_path).unwrap());

        let setup = Setup {
            port: crate::mounts::free_port(),
            user: "u".into(),
            pass: "p".into(),
            index_path,
            cache_dir: dir.clone(),
            config: tdrive::Config {
                bot_token: "1:x".into(),
                chat_id: "1".into(),
                key: tdrive::new_key(),
            },
        };
        let port = setup.port;
        let mut bridge = start(setup).unwrap();

        let unauth = request(port, None, "PROPFIND /", "Depth: 0\r\n");
        assert!(unauth.starts_with("HTTP/1.1 401"));

        let auth = "Basic dTpw";
        let root = request(
            port,
            Some(auth),
            "PROPFIND /",
            "Depth: 1\r\nContent-Length: 0\r\n",
        );
        assert!(root.starts_with("HTTP/1.1 207"), "{root}");
        assert!(root.contains("<D:multistatus"));
        assert!(root.contains("<D:href>/</D:href>"));

        let no_length = request(port, Some(auth), "PUT /x.bin", "");
        assert!(no_length.starts_with("HTTP/1.1 411"));

        bridge.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn request(port: u16, auth: Option<&str>, line: &str, extra: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let auth = auth
            .map(|value| format!("Authorization: {value}\r\n"))
            .unwrap_or_default();
        let text = format!(
            "{line} HTTP/1.1\r\nHost: 127.0.0.1\r\n{extra}{auth}Connection: close\r\n\r\n"
        );
        stream.write_all(text.as_bytes()).unwrap();
        let mut out = String::new();
        stream.read_to_string(&mut out).unwrap();
        out
    }
}


