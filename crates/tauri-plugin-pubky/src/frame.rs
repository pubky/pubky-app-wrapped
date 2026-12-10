//! Binary answers for reads, so bodies cross IPC as bytes and one batch needs one frame.

/// What one read came to. Each kind keeps its own slot in the frame so the page can tell them apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fetched {
    /// Any HTTP answer, 404 included.
    Response {
        status: u16,
        body: Vec<u8>,
    },
    /// Larger than the caller's `maxBytes`; the body was not read.
    TooLarge {
        status: u16,
    },
    RateLimited {
        retry_after_ms: Option<u64>,
    },
    Unreachable(String),
    Invalid(String),
    /// Stopped by `request_cancel`.
    Canceled,
}

pub(crate) const RESPONSE: u8 = 0;
pub(crate) const TOO_LARGE: u8 = 1;
pub(crate) const UNREACHABLE: u8 = 2;
pub(crate) const RATE_LIMITED: u8 = 3;
pub(crate) const INVALID: u8 = 4;
pub(crate) const CANCELED: u8 = 5;

/// Per item `u8 kind, u16 status, u32 len, bytes`, big endian, in request order. A rate-limited item carries its
/// `Retry-After` as a `u32` of milliseconds when the homeserver sent one; failures carry their message.
pub(crate) fn encode(items: &[Fetched]) -> Vec<u8> {
    let size = items.iter().map(|item| 7 + payload(item).len()).sum();
    let mut out = Vec::with_capacity(size);
    for item in items {
        let (kind, status) = match item {
            Fetched::Response { status, .. } => (RESPONSE, *status),
            Fetched::TooLarge { status } => (TOO_LARGE, *status),
            Fetched::RateLimited { .. } => (RATE_LIMITED, 429),
            Fetched::Unreachable(_) => (UNREACHABLE, 0),
            Fetched::Invalid(_) => (INVALID, 0),
            Fetched::Canceled => (CANCELED, 0),
        };
        let payload = payload(item);
        out.push(kind);
        out.extend_from_slice(&status.to_be_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&payload);
    }
    out
}

fn payload(item: &Fetched) -> std::borrow::Cow<'_, [u8]> {
    match item {
        Fetched::Response { body, .. } => body.as_slice().into(),
        Fetched::TooLarge { .. } | Fetched::Canceled => (&[][..]).into(),
        Fetched::RateLimited { retry_after_ms } => match retry_after_ms {
            Some(ms) => u32::try_from(*ms).unwrap_or(u32::MAX).to_be_bytes().to_vec().into(),
            None => (&[][..]).into(),
        },
        Fetched::Unreachable(message) | Fetched::Invalid(message) => message.as_bytes().into(),
    }
}

/// `u16 status` then the body: the single read's answer.
pub(crate) fn status_body(status: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + body.len());
    out.extend_from_slice(&status.to_be_bytes());
    out.extend_from_slice(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's decoder, written again here so the layout is pinned from both sides.
    fn decode(mut frame: &[u8]) -> Vec<(u8, u16, Vec<u8>)> {
        let mut out = Vec::new();
        while !frame.is_empty() {
            let kind = frame[0];
            let status = u16::from_be_bytes([frame[1], frame[2]]);
            let len = u32::from_be_bytes([frame[3], frame[4], frame[5], frame[6]]) as usize;
            out.push((kind, status, frame[7..7 + len].to_vec()));
            frame = &frame[7 + len..];
        }
        out
    }

    #[test]
    fn items_keep_request_order_and_layout() {
        let frame = encode(&[
            Fetched::Response {
                status: 200,
                body: b"{}".to_vec(),
            },
            Fetched::Response {
                status: 404,
                body: Vec::new(),
            },
            Fetched::TooLarge { status: 200 },
            Fetched::RateLimited {
                retry_after_ms: Some(2_000),
            },
            Fetched::RateLimited { retry_after_ms: None },
            Fetched::Unreachable("down".into()),
            Fetched::Invalid("bad url".into()),
            Fetched::Canceled,
        ]);
        assert_eq!(
            decode(&frame),
            vec![
                (RESPONSE, 200, b"{}".to_vec()),
                (RESPONSE, 404, vec![]),
                (TOO_LARGE, 200, vec![]),
                (RATE_LIMITED, 429, 2_000u32.to_be_bytes().to_vec()),
                (RATE_LIMITED, 429, vec![]),
                (UNREACHABLE, 0, b"down".to_vec()),
                (INVALID, 0, b"bad url".to_vec()),
                (CANCELED, 0, vec![]),
            ]
        );
    }

    #[test]
    fn an_empty_batch_is_an_empty_frame() {
        assert!(encode(&[]).is_empty());
    }

    #[test]
    fn status_comes_before_the_body() {
        assert_eq!(status_body(201, b"ok"), vec![0, 201, b'o', b'k']);
    }
}
