use super::*;
use chausar_kernel::Code;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncReadExt, duplex};

const PROMPT: &str = r#"{"text":"synthetic approval"}"#;
const NEXT: &str = "{\"next\":true}\n";

fn guarded(line: &str, allowed: Arc<AtomicBool>) -> (Outgoing, oneshot::Receiver<Result<bool>>) {
    let (reply, sent) = oneshot::channel();
    let guard: DispatchGuard = Arc::new(move |dispatch| {
        if allowed.load(Ordering::Relaxed) {
            dispatch();
            Ok(())
        } else {
            Err(Error::new(Code::NotAllowedNow, "Synthetic approval revoked."))
        }
    });
    (Outgoing { line: line.into(), guarded: Some((guard, reply)) }, sent)
}

#[tokio::test]
async fn revocation_under_pipe_backpressure_aborts_the_frame() {
    let (stdin, mut child) = duplex(PROMPT.len() - 1);
    let (queue, lines) = mpsc::channel(2);
    let (stop, gone) = (CancellationToken::new(), CancellationToken::new());
    let mut writer = std::pin::pin!(write_lines(stdin, lines, stop.clone(), gone.clone()));
    let allowed = Arc::new(AtomicBool::new(true));
    let (message, mut sent) = guarded(PROMPT, allowed.clone());
    assert!(queue.try_send(message).is_ok());
    assert!(queue.try_send(Outgoing { line: NEXT.trim_end().into(), guarded: None }).is_ok());

    // The pipe has room for all but the last JSON byte and newline.
    assert!(futures::poll!(&mut writer).is_pending());
    allowed.store(false, Ordering::Relaxed);
    let mut prefix = vec![0; PROMPT.len() - 1];
    assert!(matches!(futures::poll!(Box::pin(child.read_exact(&mut prefix))), Poll::Ready(Ok(_))));
    assert_eq!(prefix.as_slice(), &PROMPT.as_bytes()[..PROMPT.len() - 1]);

    assert!(futures::poll!(&mut writer).is_pending());
    assert_eq!(sent.try_recv().unwrap().unwrap_err().code, Code::NotAllowedNow);
    assert!(stop.is_cancelled());
    assert!(queue.is_closed());
    assert!(futures::poll!(Box::pin(child.read_u8())).is_pending());
    gone.cancel();
    writer.await;
    assert_eq!(child.read(&mut [0]).await.unwrap(), 0);
}

#[tokio::test]
async fn dropping_a_backpressured_prompt_stops_the_writer() {
    let (stdin, mut child) = duplex(1);
    let (queue, lines) = mpsc::channel(1);
    let (stop, gone) = (CancellationToken::new(), CancellationToken::new());
    let mut writer = std::pin::pin!(write_lines(stdin, lines, stop.clone(), gone.clone()));
    let (message, sent) = guarded(PROMPT, Arc::new(AtomicBool::new(true)));
    assert!(queue.try_send(message).is_ok());
    assert!(futures::poll!(&mut writer).is_pending());

    drop(sent);
    assert!(futures::poll!(&mut writer).is_pending());
    assert!(stop.is_cancelled());
    assert!(queue.is_closed());
    gone.cancel();
    writer.await;
    let mut prefix = Vec::new();
    child.read_to_end(&mut prefix).await.unwrap();
    assert_eq!(prefix.as_slice(), b"{");
}

#[tokio::test]
async fn refusal_before_writing_leaves_the_pipe_available() {
    let (stdin, mut child) = duplex(2 * PROMPT.len());
    let (queue, lines) = mpsc::channel(2);
    let (stop, gone) = (CancellationToken::new(), CancellationToken::new());
    let (blocked, refused) = guarded(PROMPT, Arc::new(AtomicBool::new(false)));
    let (allowed, sent) = guarded(PROMPT, Arc::new(AtomicBool::new(true)));
    assert!(queue.try_send(blocked).is_ok());
    assert!(queue.try_send(allowed).is_ok());
    drop(queue);

    write_lines(stdin, lines, stop.clone(), gone).await;
    assert_eq!(refused.await.unwrap().unwrap_err().code, Code::NotAllowedNow);
    assert!(sent.await.unwrap().unwrap());
    assert!(!stop.is_cancelled());
    let mut received = String::new();
    child.read_to_string(&mut received).await.unwrap();
    assert_eq!(received, format!("{PROMPT}\n"));
}

#[tokio::test]
async fn acp_allow_reply_rechecks_access_before_completing_the_frame() {
    let allow =
        r#"{"jsonrpc":"2.0","id":"permission","result":{"outcome":{"outcome":"selected","optionId":"yes"}}}"#;
    let (stdin, mut child) = duplex(allow.len() - 1);
    let (queue, lines) = mpsc::channel(2);
    let (stop, gone) = (CancellationToken::new(), CancellationToken::new());
    let mut writer = std::pin::pin!(write_lines(stdin, lines, stop.clone(), gone.clone()));
    let allowed = Arc::new(AtomicBool::new(true));
    let (message, mut receipt) = guarded(allow, allowed.clone());
    assert!(queue.try_send(message).is_ok());
    assert!(queue.try_send(Outgoing { line: NEXT.trim_end().into(), guarded: None }).is_ok());

    assert!(futures::poll!(&mut writer).is_pending());
    assert!(matches!(receipt.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
    allowed.store(false, Ordering::Relaxed);
    let mut prefix = vec![0; allow.len() - 1];
    child.read_exact(&mut prefix).await.unwrap();

    assert!(futures::poll!(&mut writer).is_pending());
    assert_eq!(receipt.try_recv().unwrap().unwrap_err().code, Code::NotAllowedNow);
    assert!(stop.is_cancelled());
    assert!(queue.is_closed());
    gone.cancel();
    writer.await;
    child.read_to_end(&mut prefix).await.unwrap();
    assert_eq!(prefix.as_slice(), &allow.as_bytes()[..allow.len() - 1]);
    assert!(serde_json::from_slice::<Value>(&prefix).is_err(), "EOF cannot complete the allow reply");
}

#[tokio::test]
async fn queued_acp_fetch_allow_reply_is_refused_after_revocation() {
    let allow =
        r#"{"jsonrpc":"2.0","id":"fetch","result":{"outcome":{"outcome":"selected","optionId":"yes"}}}"#;
    let cancelled = r#"{"jsonrpc":"2.0","id":"fetch","result":{"outcome":{"outcome":"cancelled"}}}"#;
    let earlier = serde_json::json!({"prompt": "x".repeat(128)}).to_string();
    let (stdin, mut child) = duplex(earlier.len());
    let (queue, lines) = mpsc::channel(2);
    let (stop, gone) = (CancellationToken::new(), CancellationToken::new());
    let mut writer = std::pin::pin!(write_lines(stdin, lines, stop.clone(), gone));
    let allowed = Arc::new(AtomicBool::new(true));
    let (message, mut receipt) = guarded(allow, allowed.clone());
    assert!(queue.try_send(Outgoing { line: earlier.clone(), guarded: None }).is_ok());
    assert!(queue.try_send(message).is_ok());

    // The earlier frame fills the pipe before the writer can start the fetch reply.
    assert!(futures::poll!(&mut writer).is_pending());
    assert!(matches!(receipt.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
    allowed.store(false, Ordering::Relaxed);
    let mut prefix = vec![0; earlier.len()];
    assert!(matches!(futures::poll!(Box::pin(child.read_exact(&mut prefix))), Poll::Ready(Ok(_))));
    assert_eq!(prefix.as_slice(), earlier.as_bytes());

    assert!(futures::poll!(&mut writer).is_pending());
    assert_eq!(receipt.try_recv().unwrap().unwrap_err().code, Code::NotAllowedNow);
    assert!(!stop.is_cancelled());
    assert!(queue.try_send(Outgoing { line: cancelled.into(), guarded: None }).is_ok());
    drop(queue);
    assert!(futures::poll!(&mut writer).is_ready());
    let mut rest = String::new();
    child.read_to_string(&mut rest).await.unwrap();
    assert_eq!(rest, format!("\n{cancelled}\n"));
}
