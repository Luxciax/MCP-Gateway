use super::*;
use axum::body::Bytes;
use futures_util::stream::unfold;
use std::io;
const MAX: usize = 4 * 1024 * 1024;
pub fn sse(r: &reqwest::Response) -> bool {
    r.headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| {
            s.split(';')
                .next()
                .unwrap()
                .trim()
                .eq_ignore_ascii_case("text/event-stream")
        })
}
// Parse complete records only. Never insert a heartbeat into a partial upstream event.
pub struct Events {
    res: reqwest::Response,
    buf: Vec<u8>,
    scan: usize,
}
impl Events {
    fn new(res: reqwest::Response) -> Self {
        Self {
            res,
            buf: vec![],
            scan: 0,
        }
    }
    async fn next(&mut self) -> Result<Option<Value>> {
        loop {
            while self.scan < self.buf.len() {
                let i = self.scan;
                self.scan += 1;
                if self.buf[i] != b'\n'
                    || !(self.buf[..=i].ends_with(b"\n\n") || self.buf[..=i].ends_with(b"\n\r\n"))
                {
                    continue;
                }
                let bytes: Vec<_> = self.buf.drain(..=i).collect();
                self.scan = 0;
                let data = std::str::from_utf8(&bytes)?
                    .lines()
                    .filter_map(|line| {
                        line.strip_prefix("data:")
                            .map(|v| v.strip_prefix(' ').unwrap_or(v))
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                if !data.trim().is_empty() {
                    return Ok(Some(serde_json::from_str(&data)?));
                }
            }
            let Some(chunk) = self.res.chunk().await? else {
                return Ok(None);
            };
            ensure!(self.buf.len() + chunk.len() <= MAX);
            self.buf.extend_from_slice(&chunk);
        }
    }
}
pub async fn message(mut res: reqwest::Response, id: &Value) -> Result<Value> {
    let value: Value = if sse(&res) {
        let mut events = Events::new(res);
        loop {
            let v = events.next().await?.ok_or(anyhow!("missing response"))?;
            if v.get("id") == Some(id) && v.get("method").is_none() {
                break v;
            }
        }
    } else {
        let mut data = vec![];
        while let Some(chunk) = res.chunk().await? {
            ensure!(data.len() + chunk.len() <= MAX);
            data.extend_from_slice(&chunk)
        }
        serde_json::from_slice(&data)?
    };
    ensure!(
        value["jsonrpc"] == "2.0"
            && value.get("id") == Some(id)
            && value.get("method").is_none()
            && (value.get("result").is_some() ^ value.get("error").is_some())
    );
    Ok(value)
}
pub fn relay(
    res: reqwest::Response, t: Target, s: Session, expected: Option<Value>,
    stop: tokio_util::sync::CancellationToken,
) -> Response {
    let seconds = t.upstream.sse_keepalive_secs;
    let body = unfold(
        (Events::new(res), s, t, expected, false, stop),
        move |(mut events, s, t, expected, done, stop)| async move {
            if done {
                return None;
            }
            let beat = tokio::time::sleep(Duration::from_secs(seconds));
            tokio::pin!(beat);
            let (data, done) = loop {
                tokio::select! {biased;
                _=s.cancel.cancelled()=>return None,
                _=stop.cancelled()=>return None,
                _=&mut beat,if seconds>0=>break (": keepalive\n\n".to_owned(),false),
                event=events.next()=>{
                let Ok(Some(v))=event else{return None};
                if v["jsonrpc"]!="2.0"{continue}
                let terminal=if let Some(m)=v["method"].as_str(){
                if !server_method(&t,m){continue}false
                }else{
                if expected.is_none()||v.get("id")!=expected.as_ref()||!(v.get("result").is_some()^v.get("error").is_some()){continue}true
                };
                break(format!("event: message\ndata: {v}\n\n"),terminal)
                }
                }
            };
            Some((
                Ok::<_, io::Error>(Bytes::from(data)),
                (events, s, t, expected, done, stop),
            ))
        },
    );
    (
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from_stream(body),
    )
        .into_response()
}
