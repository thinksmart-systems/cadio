//! An authenticated socket wakes the native UI thread only when a client has work.
use super::state::Workbench;
use crate::agent::{AgentCore, Channel, Next, Request, Response};
use nsh_core::element::{Signal, cleanup, effect, spawn};
use std::cell::{Cell, RefCell};
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread;

struct Call {
    request: Request,
    reply: mpsc::Sender<Response>,
    active: Arc<AtomicBool>,
    clients: Arc<AtomicUsize>,
}

struct Listener {
    path: PathBuf,
    active: Arc<AtomicBool>,
    connected: Arc<Mutex<Vec<Weak<UnixStream>>>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Listener {
    fn open(
        sender: async_channel::Sender<Call>,
        core: &AgentCore,
        directory: Option<PathBuf>,
    ) -> io::Result<Self> {
        let directory = match directory {
            Some(path) => path,
            None => crate::agent::channel::run_dir()?,
        };
        let path = directory.join("agent.sock");
        if crate::agent::channel::listening(&path) {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "another Cadio window is listening",
            ));
        }
        let channel = Channel::open_in(&directory)?;
        let path = channel.socket().to_owned();
        let token = channel.token_path().display().to_string();
        let active = Arc::new(AtomicBool::new(true));
        let connected = Arc::new(Mutex::new(Vec::<Weak<UnixStream>>::new()));
        let running = active.clone();
        let sockets = connected.clone();
        let thread = thread::Builder::new()
            .name("cadio-window-agent".into())
            .spawn(move || {
                while let Ok(mut client) = channel.accept() {
                    let Ok(stream) = client.socket_handle() else {
                        continue;
                    };
                    let stream = Arc::new(stream);
                    {
                        let mut sockets = sockets.lock().unwrap_or_else(|e| e.into_inner());
                        if !running.load(Ordering::Acquire) {
                            break;
                        }
                        sockets.retain(|socket| socket.strong_count() > 0);
                        sockets.push(Arc::downgrade(&stream));
                    }
                    let sender = sender.clone();
                    let clients = channel.clients();
                    let active = running.clone();
                    thread::spawn(move || {
                        let _keep_alive = stream;
                        while active.load(Ordering::Acquire) {
                            let (response, close) = match client.next_request() {
                                Some(Ok(Next::Request(request))) => {
                                    let (reply, result) = mpsc::channel();
                                    if sender
                                        .send_blocking(Call {
                                            request,
                                            reply,
                                            active: active.clone(),
                                            clients: clients.clone(),
                                        })
                                        .is_err()
                                    {
                                        break;
                                    }
                                    let Ok(response) = result.recv() else {
                                        break;
                                    };
                                    (response, false)
                                }
                                Some(Ok(Next::Refused { response, close })) => (response, close),
                                _ => break,
                            };
                            if client.answer(&response).is_err() || close {
                                break;
                            }
                        }
                    });
                }
                channel.close();
            })?;
        core.listening(Some(path.display().to_string()), Some(token));
        Ok(Self {
            path,
            active,
            connected,
            thread: Some(thread),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        for stream in self
            .connected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(Weak::upgrade)
        {
            let _ = stream.shutdown(Shutdown::Read);
        }
        let _ = UnixStream::connect(&self.path);
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

static CLI_AGENT_STARTUP: AtomicBool = AtomicBool::new(false);

/// Request starting the local Unix-socket agent listener on desktop launch (`cadio --agent`).
pub fn request_agent_startup() {
    CLI_AGENT_STARTUP.store(true, Ordering::Relaxed);
}

pub(super) fn report_domain_presence(
    presence: &nsh_ui_sdk::AgentPresenceStore,
    registry: &crate::session::Registry,
    request_id: &str,
    ok: bool,
) {
    if matches!(
        request_id,
        "ui.sdk_snapshot" | "ui.sdk_act" | "agent.status" | "agent.journal" | "system.commands"
    ) {
        return;
    }
    let command = registry.get(request_id);
    if command.is_some_and(|cmd| cmd.group == crate::session::Group::Observe) {
        return;
    }
    let label = command.map(|cmd| cmd.label.to_owned());
    let detail = (!ok).then(|| "refused".to_owned());
    presence.report_domain_action(
        super::cadio_agent_actor(),
        request_id.to_owned(),
        label,
        detail,
    );
}

pub(super) fn mount(
    workbench: Rc<RefCell<Workbench>>,
    core: Rc<RefCell<AgentCore>>,
    sdk_bridge: nsh_ui_sdk::LiveAgentBridge,
    presence: nsh_ui_sdk::AgentPresenceStore,
    changed: Signal<u64>,
) {
    let (sender, receiver) = async_channel::bounded::<Call>(32);
    let listener = Rc::new(RefCell::new(None::<Listener>));
    let ui = workbench.clone();
    let dispatch = core.clone();
    let _task = spawn(async move {
        while let Ok(call) = receiver.recv().await {
            if !call.active.load(Ordering::Acquire) {
                let _ = call
                    .reply
                    .send(Response::refused("stopped", "the window stopped listening"));
                continue;
            }
            let request_id = call.request.id.clone();
            let mut core = dispatch.borrow_mut();
            core.clients(call.clients.load(Ordering::Relaxed));
            let response = super::state::answer_agent_with_sdk(
                &ui,
                &mut core,
                Some(&sdk_bridge),
                call.request,
            );
            report_domain_presence(&presence, &ui.borrow().registry, &request_id, response.ok);
            let _ = call.reply.send(response);
            drop(core);
            changed.update(|version| *version = version.wrapping_add(1));
        }
    });
    let close = listener.clone();
    cleanup(move || {
        close.borrow_mut().take();
    });
    let startup = Cell::new(
        CLI_AGENT_STARTUP.load(Ordering::Relaxed)
            || std::env::var_os("CADIO_AGENT").is_some_and(|v| v != "0"),
    );
    effect(move || {
        changed.get();
        let requested = workbench.borrow_mut().take_agent_request();
        let Some(enable) = requested.or(startup.replace(false).then_some(true)) else {
            return;
        };
        let mut current = listener.borrow_mut();
        let core = core.borrow();
        if enable && current.is_none() {
            let directory = workbench.borrow().agent_directory.clone();
            match Listener::open(sender.clone(), &core, directory) {
                Ok(new) => *current = Some(new),
                Err(e) => {
                    workbench.borrow_mut().status = format!("Could not open agent channel: {e}")
                }
            }
        } else if !enable {
            current.take();
            core.listening(None, None);
        }
        if let Ok(state) = core.state().lock() {
            workbench.borrow_mut().agent = state.clone();
        }
    });
}
