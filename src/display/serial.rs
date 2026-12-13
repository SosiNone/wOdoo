use serialport::{ClearBuffer, DataBits, FlowControl, Parity, SerialPort, StopBits};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread,
    time::Duration,
};

const IO_TIMEOUT: Duration = Duration::from_millis(20);
const INPUT_LIMIT: usize = 4096;

#[derive(Default)]
pub(super) struct Input {
    pub bytes: Vec<u8>,
    pub overflow: bool,
}

pub(super) enum Event {
    Opened(Option<String>),
    Sent,
    Closed(Result<(), String>),
}

pub(super) struct Worker {
    requests: SyncSender<Vec<u8>>,
    events: Receiver<Event>,
    input: Arc<Mutex<Input>>,
    stop: Arc<AtomicBool>,
}

#[cfg(test)]
pub(super) struct TestPort {
    pub sent: Receiver<Vec<u8>>,
    pub events: mpsc::Sender<Event>,
    pub input: Arc<Mutex<Input>>,
    pub stop: Arc<AtomicBool>,
}

impl Worker {
    #[cfg(test)]
    pub(super) fn test_pair() -> (Self, TestPort) {
        let (requests, sent) = mpsc::sync_channel(1);
        let (send, events) = mpsc::channel();
        let input = Arc::new(Mutex::new(Input::default()));
        let stop = Arc::new(AtomicBool::new(false));
        (
            Self {
                requests,
                events,
                input: input.clone(),
                stop: stop.clone(),
            },
            TestPort {
                sent,
                events: send,
                input,
                stop,
            },
        )
    }

    pub(super) fn open(name: &str) -> io::Result<Self> {
        let name = name.to_owned();
        Self::spawn(move || {
            let mut port = serialport::new(&name, 115_200)
                .data_bits(DataBits::Eight)
                .stop_bits(StopBits::One)
                .parity(Parity::None)
                .flow_control(FlowControl::None)
                .timeout(IO_TIMEOUT)
                .dtr_on_open(true)
                .open()
                .map_err(|error| {
                    let message = format!("Could not open {name}: {error}");
                    if error.kind() == serialport::ErrorKind::NoDevice {
                        format!("{message} Check the cable or release the port in the other app.")
                    } else {
                        message
                    }
                })?;
            let warning = port
                .write_request_to_send(false)
                .err()
                .map(|error| format!("Could not set RTS on {name}: {error}"));
            let _ = port.clear(ClearBuffer::Input);
            Ok((port, warning))
        })
    }

    pub(super) fn spawn(
        open: impl FnOnce() -> Result<(Box<dyn SerialPort>, Option<String>), String> + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, outgoing) = mpsc::sync_channel(1);
        let (events, incoming) = mpsc::channel();
        let input = Arc::new(Mutex::new(Input::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let received = input.clone();
        let stopping = stop.clone();
        thread::Builder::new()
            .name("odoo-display".into())
            .spawn(move || {
                let result = open().and_then(|(mut port, warning)| {
                    let _ = events.send(Event::Opened(warning));
                    run(port.as_mut(), &outgoing, &events, &received, &stopping)
                    // The port is dropped before Closed tells the app it can open another.
                });
                let _ = events.send(Event::Closed(result));
            })?;
        Ok(Self {
            requests,
            events: incoming,
            input,
            stop,
        })
    }

    pub(super) fn send(&self, bytes: Vec<u8>) -> bool {
        self.requests.try_send(bytes).is_ok()
    }

    pub(super) fn event(&self) -> Option<Event> {
        match self.events.try_recv() {
            Ok(event) => Some(event),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Event::Closed(Err(
                "Display worker stopped unexpectedly.".into(),
            ))),
        }
    }

    pub(super) fn take_input(&self) -> Input {
        std::mem::take(&mut *self.input.lock().unwrap())
    }

    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    port: &mut dyn SerialPort,
    outgoing: &Receiver<Vec<u8>>,
    events: &mpsc::Sender<Event>,
    received: &Mutex<Input>,
    stopping: &AtomicBool,
) -> Result<(), String> {
    let mut buffer = [0; 1024];
    while !stopping.load(Ordering::Acquire) {
        match outgoing.try_recv() {
            Ok(bytes) => {
                port.write_all(&bytes)
                    .map_err(|error| format!("Display write failed: {error}"))?;
                let _ = events.send(Event::Sent);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => break,
        }
        match port.read(&mut buffer) {
            Ok(0) => return Err("Display connection closed.".into()),
            Ok(count) => {
                let mut input = received.lock().unwrap();
                if input.bytes.len() + count > INPUT_LIMIT {
                    input.bytes.clear();
                    input.overflow = true;
                }
                input.bytes.extend_from_slice(&buffer[..count]);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(format!("Display connection lost: {error}")),
        }
    }
    Ok(())
}
