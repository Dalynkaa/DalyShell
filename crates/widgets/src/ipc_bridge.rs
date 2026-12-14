//! Background Tokio IPC bridge connecting GPUI views cleanly to `dalyshell-core`.

use daly_ipc::{IpcClient, IpcEvent, IpcRequest, IpcResponse, ShellSnapshot};
use tokio::sync::mpsc;

/// Messages delivered from the background IPC thread to a GPUI view.
#[derive(Debug, Clone)]
pub enum BridgeMsg {
    Connected(Box<ShellSnapshot>),
    Disconnected,
    Event(IpcEvent),
}

/// Handle held by GPUI views to send non-blocking IPC requests and receive live updates.
#[derive(Clone)]
pub struct CoreIpcBridge {
    cmd_tx: mpsc::UnboundedSender<IpcRequest>,
}

impl CoreIpcBridge {
    /// Start a dedicated Tokio background worker that keeps `dalyshell-core` connected
    /// and streams `BridgeMsg` updates to the returned unbounded receiver.
    pub fn connect() -> (Self, mpsc::UnboundedReceiver<BridgeMsg>) {
        let (msg_tx, msg_rx) = mpsc::unbounded_channel();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<IpcRequest>();

        std::thread::Builder::new()
            .name("dalyshell-ipc-bridge".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let client = IpcClient::default();

                    // Spawn outgoing request dispatcher
                    let out_client = client.clone();
                    tokio::spawn(async move {
                        while let Some(req) = cmd_rx.recv().await {
                            let _ = out_client.request(&req).await;
                        }
                    });

                    // Maintain persistent subscription with automatic reconnect
                    loop {
                        match client.get_state().await {
                            Ok(snapshot) => {
                                if msg_tx
                                    .send(BridgeMsg::Connected(Box::new(snapshot)))
                                    .is_err()
                                {
                                    break;
                                }
                            }
                            Err(_) => {
                                if msg_tx.send(BridgeMsg::Disconnected).is_err() {
                                    break;
                                }
                                tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                                continue;
                            }
                        }

                        match client.subscribe().await {
                            Ok(mut sub) => {
                                while let Ok(evt) = sub.next_event().await {
                                    if msg_tx.send(BridgeMsg::Event(evt)).is_err() {
                                        return;
                                    }
                                }
                            }
                            Err(_) => {
                                tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
                            }
                        }

                        if msg_tx.send(BridgeMsg::Disconnected).is_err() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                    }
                });
            })
            .ok();

        (Self { cmd_tx }, msg_rx)
    }

    pub fn send(&self, req: IpcRequest) {
        let _ = self.cmd_tx.send(req);
    }

    /// Query connected `LauncherProvider` extensions synchronously via a short-lived Tokio helper.
    pub fn query_launcher_extensions(query: String) -> Vec<daly_extensions::LauncherItem> {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return Vec::new();
        };
        rt.block_on(async move {
            let client = IpcClient::default();
            match client
                .request(&IpcRequest::QueryLauncherProviders { query })
                .await
            {
                Ok(IpcResponse::LauncherResults { items }) => items,
                _ => Vec::new(),
            }
        })
    }
}
