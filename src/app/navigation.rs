use super::{egui, win, PaneId, PathBuf, VeloApp};
use crossbeam_channel::{bounded, Receiver, TryRecvError};
use std::collections::HashMap;

enum NavCheck {
    Dir,
    File,
    BitLockerLocked(String),
    Error(String),
}

struct Pending {
    tab_id: u64,
    target: PathBuf,
    select: Option<PathBuf>,
    history_idx: Option<usize>,
    result: Receiver<NavCheck>,
}

/// Dropping the previous receiver makes late responses harmless, even if
/// Windows is still waiting for a disconnected share to time out.
#[derive(Default)]
pub(super) struct Navigation(HashMap<PaneId, Pending>);

impl Navigation {
    pub(super) fn is_pending(&self, pane: PaneId) -> bool {
        self.0.contains_key(&pane)
    }

    pub(super) fn cancel(&mut self, pane: PaneId) {
        self.0.remove(&pane);
    }
}

impl VeloApp {
    pub(super) fn navigate_pane(
        &mut self,
        pane: PaneId,
        target: PathBuf,
        select: Option<PathBuf>,
        history_idx: Option<usize>,
        ctx: &egui::Context,
    ) {
        self.navigation.cancel(pane);
        let tab_id = self.pane(pane).active().id;
        let (tx, result) = bounded(1);
        let path = target.clone();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("velo-navigate".into())
            .spawn(move || {
                let outcome = match std::fs::metadata(&path) {
                    Ok(m) if m.is_dir() => NavCheck::Dir,
                    Ok(_) => NavCheck::File,
                    Err(e) => {
                        if let Some(root) = win::drives::drive_root_for_path(&path) {
                            let is_fve = e.raw_os_error().is_some_and(|c| {
                                win::drives::is_bitlocker_locked_win32_error(c as u32)
                            });
                            if is_fve || win::drives::is_drive_bitlocker_locked(&root) {
                                NavCheck::BitLockerLocked(root)
                            } else {
                                NavCheck::Error(e.to_string())
                            }
                        } else {
                            NavCheck::Error(e.to_string())
                        }
                    }
                };
                if tx.send(outcome).is_ok() {
                    repaint.request_repaint();
                }
            });
        if let Err(e) = spawned {
            self.set_toast(e.to_string(), true);
            return;
        }
        self.navigation.0.insert(
            pane,
            Pending {
                tab_id,
                target,
                select,
                history_idx,
                result,
            },
        );
        ctx.request_repaint();
    }

    pub(super) fn poll_navigation(&mut self, ctx: &egui::Context) {
        for pane in [PaneId::Left, PaneId::Right] {
            let Some(request) = self.navigation.0.get(&pane) else {
                continue;
            };
            let result = match request.result.try_recv() {
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => NavCheck::Error("interrupted".to_string()),
                Ok(result) => result,
            };
            let Some(request) = self.navigation.0.remove(&pane) else {
                continue;
            };
            if self.pane(pane).active().id != request.tab_id {
                continue;
            }
            match result {
                NavCheck::Dir => self.enter_directory(
                    pane,
                    request.target,
                    request.select,
                    request.history_idx,
                    ctx,
                ),
                NavCheck::File => {
                    if let Err(e) = win::shell::open_with_default(&request.target) {
                        self.set_toast(e, true);
                    }
                }
                NavCheck::BitLockerLocked(root) => {
                    self.start_bitlocker_unlock(pane, root, ctx);
                }
                NavCheck::Error(e) => {
                    self.set_toast(format!("{}: {e}", request.target.display()), true);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelling_one_pane_discards_only_its_late_reply() {
        let mut nav = Navigation::default();
        let mut senders = Vec::new();
        for pane in [PaneId::Left, PaneId::Right] {
            let (tx, result) = bounded(1);
            senders.push(tx);
            nav.0.insert(
                pane,
                Pending {
                    tab_id: 1,
                    target: PathBuf::new(),
                    select: None,
                    history_idx: None,
                    result,
                },
            );
        }
        nav.cancel(PaneId::Left);
        assert!(senders[0].send(NavCheck::Dir).is_err());
        assert!(senders[1].send(NavCheck::Dir).is_ok());
        assert!(nav.is_pending(PaneId::Right));
    }
}
