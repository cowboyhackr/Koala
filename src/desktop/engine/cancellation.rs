//! Keep only weak references to the HTTP clients owned by this job.
//! Stop closes their sockets even while the worker is blocked in a read.
use crate::store::Result;
use std::{
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
pub struct Signal {
    set: AtomicBool,
    active: Mutex<Vec<Weak<ureq::Agent>>>,
}

impl Signal {
    pub fn load(&self, order: Ordering) -> bool {
        self.set.load(order)
    }

    pub fn store(&self, value: bool, order: Ordering) {
        self.set.store(value, order);
        if value {
            let active =
                std::mem::take(&mut *self.active.lock().unwrap_or_else(|e| e.into_inner()));
            for client in active.into_iter().filter_map(|c| c.upgrade()) {
                client.as_ref().clone().shutdown();
            }
        }
    }

    pub(super) fn flag(&self) -> &AtomicBool {
        &self.set
    }

    // Hold the returned handle until the response body has been consumed.
    pub(crate) fn client(&self, timeout: impl Into<Option<Duration>>) -> Result<Arc<ureq::Agent>> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        // Check under the registration lock, so Stop cannot miss a new client.
        if self.load(Ordering::Acquire) {
            return Err("Stopped.".into());
        }
        let http = Arc::new(super::client(timeout));
        active.retain(|c| c.strong_count() != 0);
        active.push(Arc::downgrade(&http));
        Ok(http)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Event, Stop, Task};
    use crate::store::Scope;
    use serde_json::json;
    use std::{
        io::{BufRead, BufReader, ErrorKind, Read, Write},
        net::{TcpListener, TcpStream},
        sync::atomic::Ordering,
        thread,
        time::{Duration, Instant},
    };
    fn receive(listener: &TcpListener) -> TcpStream {
        let end = Instant::now() + Duration::from_secs(3);
        listener.set_nonblocking(true).unwrap();
        let mut socket = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < end => {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("Missing test request: {e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut size = 0;
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                size = n.trim().parse().unwrap();
            }
        }
        reader.read_exact(&mut vec![0; size]).unwrap();
        socket
    }

    fn assert_closed(mut socket: TcpStream) {
        match socket.read(&mut [0u8]) {
            Ok(0) => {}
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
            result => panic!("Request remained open: {result:?}"),
        }
    }

    #[test]
    fn stop_interrupts_headers_and_stalled_stream_without_retry() {
        for partial in [false, true] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let server = format!("http://{}", listener.local_addr().unwrap());
            let mut scope = Scope {
                minutes: 1,
                steps: 1,
                ..Default::default()
            };
            scope.grants.policy.retries = 1;
            let task = Task {
                server,
                body: json!({"model":"selected","stream":true,"messages":[]}),
                scope,
                connections: vec![],
                owner: "test".into(),
                paused: Default::default(),
            };
            let stop = Stop::default();
            let signal = stop.clone();
            let (tx, rx) = async_channel::unbounded();
            let worker = thread::spawn(move || task.run(&tx, signal));
            let mut socket = receive(&listener);
            if partial {
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n{}\n",json!({"message":{"content":"first"},"done":false})).unwrap();
                let end = Instant::now() + Duration::from_secs(3);
                loop {
                    if let Ok(Event::Chunk(text, _)) = rx.try_recv() {
                        assert_eq!(text, "first");
                        break;
                    }
                    assert!(Instant::now() < end, "Missing first frame");
                    thread::sleep(Duration::from_millis(5));
                }
            }
            stop.store(true, Ordering::Release);
            assert_closed(socket);
            assert_eq!(worker.join().unwrap().unwrap_err(), "Stopped.");
            let mut recorded = false;
            while let Ok(event) = rx.try_recv() {
                match event {
                    Event::Response(text, _) => recorded = text == "first",
                    Event::Attempt(_) | Event::Final(_) | Event::ToolStarted(_) => {
                        panic!("Continued after Stop")
                    }
                    _ => {}
                }
            }
            assert_eq!(recorded, partial);
            assert!(stop.client(None).is_err());
        }
    }

    #[test]
    fn only_the_selected_job_loses_its_sockets() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let job = Stop::default();
        let other = Stop::default();
        let start = |stop: &Stop| {
            let http = stop.client(Duration::from_secs(6)).unwrap();
            let url = url.clone();
            let worker = thread::spawn(move || http.get(url).call().is_ok());
            (worker, receive(&listener))
        };
        let (one, a) = start(&job);
        let (two, b) = start(&other);
        let (three, c) = start(&job);
        job.store(true, Ordering::Release);
        assert_closed(a);
        assert_closed(c);
        let mut b = b;
        b.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        assert!(!one.join().unwrap());
        assert!(two.join().unwrap());
        assert!(!three.join().unwrap());
    }
}
