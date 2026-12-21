//! Ollama 로컬 API 조회 (/api/ps, /api/show).
//!
//! 외부 HTTP 크레이트 없이 HTTP/1.0 으로 127.0.0.1 에 직접 요청한다.
//! (HTTP/1.0 이면 서버가 chunked 인코딩 없이 연결 종료로 본문 끝을 알린다.)
//!
//! Ollama 를 쓰지 않는 컴퓨터에서 헛걸음하지 않도록:
//! - "localhost" 이름 풀이 없이 127.0.0.1 로 바로 접속한다 (Ollama 기본 주소).
//!   Windows 는 닫힌 포트 접속도 재시도 후에야 실패해서, ::1 · 127.0.0.1 을 차례로 시도하면 수집이 1~2초 멈출 수 있다.
//! - ollama 프로세스가 없으면 30초에 한 번만 확인한다 (Docker 등 프로세스 이름이 다른 경우를 위해 완전히 끄지는 않는다).

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::state::{OllamaApi, OllamaDetails};

const OLLAMA_PORT: u16 = 11434;
const OLLAMA_HOST: &str = "127.0.0.1:11434";
/// ollama 프로세스가 보이지 않을 때 확인 간격
const NO_PROCESS_PROBE: Duration = Duration::from_secs(30);

fn http(method: &str, path: &str, body: &str, timeout: Duration) -> Option<String> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, OLLAMA_PORT));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    let req = format!(
        "{method} {path} HTTP/1.0\r\nHost: {OLLAMA_HOST}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status = head.lines().next()?.split_whitespace().nth(1)?;
    (status == "200").then(|| body.to_string())
}

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// 현재 로드된 모델 중 VRAM 을 가장 많이 쓰는 모델. 없으면 None.
/// `process_seen`: 프로세스 목록에 ollama 가 있는지. 없으면 30초에 한 번만 접속해 본다.
pub fn running_model(process_seen: bool) -> Option<OllamaApi> {
    static LAST_PROBE: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST_PROBE.lock().unwrap_or_else(|e| e.into_inner());
        if !process_seen && last.is_some_and(|t| t.elapsed() < NO_PROCESS_PROBE) {
            return None;
        }
        *last = Some(Instant::now());
    }
    let body = http("GET", "/api/ps", "", Duration::from_secs(1))?;
    let v: Value = serde_json::from_str(&body).ok()?;
    let models = v.get("models")?.as_array()?;
    let m = models.iter().max_by_key(|m| m.get("size_vram").and_then(Value::as_u64).unwrap_or(0))?;
    let name = m.get("name")?.as_str()?.to_string();
    let model = m.get("model").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(&name).to_string();
    let size = m.get("size").and_then(Value::as_u64).unwrap_or(0) as f64;
    let vram = m.get("size_vram").and_then(Value::as_u64).unwrap_or(0) as f64;
    Some(OllamaApi {
        name,
        model,
        vram_gb: vram / GIB,
        size_gb: size / GIB,
        context: m.get("context_length").and_then(Value::as_u64).unwrap_or(0),
        offload_pct: if size > 0.0 { vram / size * 100.0 } else { 0.0 },
    })
}

/// POST /api/show 로 모델 아키텍처 메타데이터 조회. 모델당 1회만 호출 (호출 측 캐시).
pub fn model_details(model: &str) -> Option<OllamaDetails> {
    let req = serde_json::json!({ "model": model }).to_string();
    let body = http("POST", "/api/show", &req, Duration::from_secs(2))?;
    let v: Value = serde_json::from_str(&body).ok()?;
    let empty = Value::Null;
    let info = v.get("model_info").unwrap_or(&empty);
    let details = v.get("details").unwrap_or(&empty);
    let s = |obj: &Value, k: &str| obj.get(k).and_then(Value::as_str).unwrap_or("").to_string();

    let arch = s(info, "general.architecture");
    let params = info.get("general.parameter_count").and_then(Value::as_f64).unwrap_or(0.0);
    let params_str = if params > 0.0 { format!("{:.1}B", params / 1e9) } else { s(details, "parameter_size") };
    let layers = info.get(format!("{arch}.block_count").as_str()).and_then(Value::as_u64).unwrap_or(0);
    Some(OllamaDetails {
        arch: if arch.is_empty() { s(details, "family") } else { arch },
        layers,
        params: params_str,
        quant: s(details, "quantization_level"),
    })
}
