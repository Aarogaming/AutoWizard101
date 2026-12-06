//! Offline Studio workstream inspection using an explicitly selected retained Devtools report.
use eframe::egui;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
};

/// Bootstrap-owned execution for an offline Operations read; library code never spawns.
pub type Execute = fn(Box<dyn FnOnce() + Send>) -> Result<(), String>;

const BOARD: &str = "docs/coordination/workstreams.json";
fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}
fn git_text(root: &Path, args: &[&str]) -> Result<String, String> {
    String::from_utf8(git(root, args)?)
        .map(|s| s.trim().to_owned())
        .map_err(|e| e.to_string())
}
struct Report {
    observer: String,
    revision: String,
    blob: String,
    card: Value,
}
fn retained_observer(root: &Path, report_file: Option<&Path>) -> String {
    fn lookup(root: &Path, file: &Path) -> Option<String> {
        let report: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        if report["kind"] != "devtools.workspace-card-preview"
            || report["version"] != 1
            || report["mode"] != "read-only"
            || report["writes_allowed"] != false
            || report["dispatch"] != false
        {
            return None;
        }
        let same_workspace = |row: &Value| {
            row["workspace"] == "autowizard101"
                && row["root"]
                    .as_str()
                    .and_then(|p| Path::new(p).canonicalize().ok())
                    .as_deref()
                    == Some(root)
        };
        if let Some(hold) = report["held"]
            .as_array()?
            .iter()
            .find(|r| same_workspace(r))
        {
            return Some(format!(
                "Workspace held ({}): {}",
                report["as_of"].as_str()?,
                hold["reason"].as_str()?
            ));
        }
        let row = report["cards"]
            .as_array()?
            .iter()
            .find(|r| same_workspace(r) && r["id"] == "autowizard101/CORE-KNOWLEDGE")?;
        Some(format!(
            "Retained Devtools proposal ({}): {} · {}",
            report["as_of"].as_str()?,
            row["card"]["agent"].as_str()?,
            row["card"]["role"].as_str()?
        ))
    }
    report_file
        .and_then(|file| lookup(root, file))
        .unwrap_or_else(|| "Devtools proposal unavailable for this checkout".into())
}
fn read(root: &Path, report_file: Option<&Path>) -> Result<Report, String> {
    let revision = git_text(root, &["rev-parse", "HEAD"])?;
    let key = format!("{revision}:{BOARD}");
    let blob = git_text(root, &["rev-parse", "--verify", &key])?;
    let document: Value = serde_json::from_slice(&git(root, &["cat-file", "blob", &blob])?)
        .map_err(|e| e.to_string())?;
    let card = document["workstreams"]
        .as_array()
        .and_then(|a| a.iter().find(|c| c["id"] == "CORE-KNOWLEDGE"))
        .ok_or("CORE-KNOWLEDGE unavailable")?
        .clone();
    Ok(Report {
        revision,
        blob,
        observer: retained_observer(root, report_file),
        card,
    })
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ticket {
    root: PathBuf,
    generation: u64,
}
#[derive(Default)]
struct Selection {
    ticket: Option<Ticket>,
    report: Option<Result<Report, String>>,
}
impl Selection {
    fn select(&mut self, root: PathBuf) -> Ticket {
        let generation = self.ticket.as_ref().map_or(1, |t| t.generation + 1);
        let ticket = Ticket { root, generation };
        self.ticket = Some(ticket.clone());
        self.report = None;
        ticket
    }
    fn accept(&mut self, t: &Ticket, r: Result<Report, String>) -> bool {
        if self.ticket.as_ref() != Some(t) {
            return false;
        }
        self.report = Some(r);
        true
    }
}
fn citation(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = root.join(rel).canonicalize().map_err(|e| e.to_string())?;
    if !p.starts_with(root) || !p.is_file() {
        return Err("Citation outside workspace or missing".into());
    }
    Ok(p)
}
pub(crate) struct View {
    report_file: Option<PathBuf>,
    executor: Option<Execute>,
    roots: Vec<PathBuf>,
    selection: Selection,
    tx: mpsc::Sender<(Ticket, Result<Report, String>)>,
    rx: mpsc::Receiver<(Ticket, Result<Report, String>)>,
    notice: String,
}
impl Default for View {
    fn default() -> Self {
        Self::new(Vec::new(), None, None)
    }
}
impl View {
    pub(crate) fn new(
        roots: Vec<PathBuf>,
        report_file: Option<PathBuf>,
        executor: Option<Execute>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            roots,
            report_file,
            executor,
            selection: Selection::default(),
            tx,
            rx,
            notice: String::new(),
        }
    }
    fn load(&mut self, i: usize) {
        let root = self.roots[i].canonicalize();
        let t = self.selection.select(
            root.as_ref()
                .cloned()
                .unwrap_or_else(|_| self.roots[i].clone()),
        );
        let file = self.report_file.clone();
        let tx = self.tx.clone();
        self.notice.clear();
        let Some(executor) = self.executor else {
            self.notice = "No Operations reader configured".into();
            return;
        };
        if let Err(error) = executor(Box::new(move || {
            let r = root
                .map_err(|e| e.to_string())
                .and_then(|root| read(&root, file.as_deref()));
            let _ = tx.send((t, r));
        })) {
            self.notice = error;
        }
    }
}
impl View {
    pub(crate) fn render(&mut self, ui: &mut egui::Ui) {
        while let Ok((t, r)) = self.rx.try_recv() {
            self.selection.accept(&t, r);
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Operations");
            if self.roots.is_empty() {
                ui.label("Set MAELSTROM_OPERATIONS_ROOTS to the checkout paths to inspect.");
            }
            if let Some(path) = &self.report_file {
                ui.label(format!("Retained report: {}", path.display()));
            }
            for i in 0..self.roots.len() {
                if ui.button(self.roots[i].display().to_string()).clicked() {
                    self.load(i)
                }
            }
            ui.separator();
            let Some(t) = self.selection.ticket.as_ref() else {
                return;
            };
            let Some(result) = &self.selection.report else {
                ui.spinner();
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
                return;
            };
            let r = match result {
                Ok(r) => r,
                Err(e) => {
                    ui.label(e);
                    return;
                }
            };
            let c = &r.card;
            ui.heading(c["title"].as_str().unwrap_or("Untitled"));
            ui.label(format!(
                "{} · {} · Owner: {}",
                c["id"], c["status"], c["owner"]
            ));
            ui.label(&r.observer);
            ui.monospace(format!("Revision {}\nBoard {}", r.revision, r.blob));
            ui.heading("Acceptance criteria");
            for v in c["acceptance_criteria"].as_array().into_iter().flatten() {
                if let Some(s) = v.as_str() {
                    ui.label(s);
                }
            }
            ui.heading("Evidence");
            for v in c["evidence"].as_array().into_iter().flatten() {
                if let Some(s) = v["path"].as_str() {
                    ui.label(v["scope"].as_str().unwrap_or(""));
                    if ui.link(s).clicked() {
                        let launch = citation(&t.root, s).and_then(|p| {
                            let pinned = git_text(
                                &t.root,
                                &["rev-parse", &format!("{}:{}", r.revision, s)],
                            )?;
                            if git_text(&t.root, &["hash-object", "--path", s, "--", s])? != pinned
                            {
                                return Err("Citation changed since this report".into());
                            }
                            Command::new("zed")
                                .arg(p)
                                .spawn()
                                .map(|_| ())
                                .map_err(|e| e.to_string())
                        });
                        self.notice = launch
                            .err()
                            .unwrap_or_else(|| "Editor launch acknowledged".into());
                    }
                }
            }
            if ui.button("Open checkout in gitr").clicked() {
                self.notice = match Command::new("gitr").arg(&t.root).spawn() {
                    Ok(_) => "Git client launch acknowledged".into(),
                    Err(e) => e.to_string(),
                };
            }
            ui.label(&self.notice);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_and_repeated_workspace_replies_cannot_replace_current_report() {
        let mut s = Selection::default();
        let a = s.select("checkout-a".into());
        let b = s.select("checkout-b".into());
        assert!(s.accept(&b, Err("current".into())));
        assert!(!s.accept(&a, Err("stale".into())));
        let newer = s.select(a.root.clone());
        assert!(s.report.is_none());
        assert!(!s.accept(&a, Err("superseded".into())));
        assert!(s.accept(&newer, Err("new".into())));
    }
}

#[cfg(test)]
mod qualification {
    use super::*;
    #[test]
    fn explicit_inputs_are_retained_without_ambient_configuration() {
        let view = View::new(
            vec![PathBuf::from("fixture-checkout")],
            Some(PathBuf::from("fixture-report.json")),
            None,
        );
        assert_eq!(view.roots, vec![PathBuf::from("fixture-checkout")]);
        assert_eq!(view.report_file, Some(PathBuf::from("fixture-report.json")));
    }
    #[test]
    fn unconfigured_dock_renders_offline_without_starting_a_reader() {
        let mut view = View::default();
        assert!(view.roots.is_empty());
        assert!(view.report_file.is_none());
        let ctx = egui::Context::default();
        let frame = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| view.render(ui));
        });
        assert!(!frame.shapes.is_empty());
        assert!(view.selection.ticket.is_none());
    }
}
