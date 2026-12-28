use super::*;
use chausar_kernel::Code;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::{AsyncReadExt, duplex};

const PROMPT: &str = r#"{"text":"synthetic approval"}"#;
const NEXT: &str = "{\"next\":true}\n";

fn guarded(allowed: Arc<AtomicBool>) -> (Outgoing, oneshot::Receiver<Result<bool>>) {
    let (reply, sent) = oneshot::channel();
    let guard: PromptGuard = Arc::new(move || {
        if allowed.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err(Error::new(Code::NotAllowedNow, "Synthetic approval revoked."))
        }
    });
    (Outgoing { line: PROMPT.into(), guarded: Some((guard, reply)) }, sent)
}

#[tokio::test]
async fn revocation_under_pipe_backpressure_aborts_the_frame() {
    let (stdin, mut child) = duplex(PROMPT.len() - 1);
    let (queue, lines) = mpsc::channel(2);
    let (stop, gone) = (CancellationToken::new(), CancellationToken::new());
    let mut writer = std::pin::pin!(write_lines(stdin, lines, stop.clone(), gone.clone()));
    let allowed = Arc::new(AtomicBool::new(true));
    let (message, mut sent) = guarded(allowed.clone());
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
    let (message, sent) = guarded(Arc::new(AtomicBool::new(true)));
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
    let (blocked, refused) = guarded(Arc::new(AtomicBool::new(false)));
    let (allowed, sent) = guarded(Arc::new(AtomicBool::new(true)));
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
