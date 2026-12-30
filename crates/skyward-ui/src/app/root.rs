//! Manual installation only. There is no persistent selection or OTA hook.
use super::*;

pub use skyward_install::module::{Change, Framework, ModuleRow, RootTool};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RootJob {
    #[default]
    Idle,
    Checking,
    Running,
    Done(String),
    Failed(String),
}

impl RootJob {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Running)
    }
}

pub const HONGKONG_KMI: &str = "android17-6.18";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum RootSource {
    #[default]
    Bundled,
    Online(String),
    Local(String),
    Restore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootTask {
    Check,
    Export,
    Apply { source: RootSource, kmi: Option<&'static str> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootChoice {
    pub source: RootSource,
    pub manual_kmi: bool,
    pub latest: Option<String>,
    pub exported: bool,
}

pub const MODULES_PER_PAGE: usize = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Modules {
    pub rows: Vec<ModuleRow>,
    pub page: usize,
    pub selected: Option<String>,
    pub error: Option<String>,
}

impl Modules {
    pub fn selected(&self) -> Option<&ModuleRow> {
        let id = self.selected.as_ref()?;
        self.rows.iter().find(|row| &row.info.id == id)
    }
}

impl App {
    pub fn set_modules(&mut self, result: Result<Vec<ModuleRow>, String>) {
        let modules = &mut self.state.modules;
        if self.state.data != Data::Open {
            *modules = Modules::default();
        } else {
            match result {
                Ok(rows) => {
                    modules.page = modules.page.min(rows.len().saturating_sub(1) / MODULES_PER_PAGE);
                    modules.rows = rows;
                    modules.error = None;
                }
                Err(message) => {
                    modules.rows.clear();
                    modules.page = 0;
                    modules.error = Some(message);
                }
            }
        }
        self.refresh();
    }

    pub(super) fn module_action(&mut self, action: Action, now: u64) -> Vec<Effect> {
        if self.state.data != Data::Open {
            self.say(self.state.lang.pick(texts::toast::OPEN_DATA_FIRST), now);
            return Vec::new();
        }
        let screen = self.screen();
        let list = &mut self.state.modules;
        match action {
            Action::Module(i) if screen == Screen::Modules => {
                if let Some(row) = list.rows.get(i) {
                    list.selected = Some(row.info.id.clone());
                    self.open(Screen::ModuleInfo);
                }
            }
            Action::ModulePage(page) if screen == Screen::Modules && page < list.rows.len().div_ceil(MODULES_PER_PAGE) => {
                list.page = page;
                *self.top_mut() = (screen, 0.0, Focus::Unset);
                self.refresh();
            }
            Action::RefreshModules if screen == Screen::Modules => return vec![Effect::ReadModules],
            Action::ChangeModule(change) if screen == Screen::ModuleInfo => {
                if let Some(row) = list.selected()
                    && row.editable
                    && !(row.removing && matches!(change, Change::Enable(_)))
                {
                    return vec![Effect::ChangeModule(row.info.id.clone(), change)];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn root_task(&mut self, task: RootTask, now: u64) -> Vec<Effect> {
        let Screen::RootInstall(tool) = self.screen() else { return Vec::new() };
        if self.state.root_job != RootJob::Idle {
            return Vec::new();
        }
        if task != RootTask::Check && self.state.data != Data::Open {
            self.say(self.state.lang.pick(texts::toast::OPEN_DATA_FIRST), now);
            return Vec::new();
        }
        self.state.root.exported = task == RootTask::Export;
        self.state.root_job = if task == RootTask::Check { RootJob::Checking } else { RootJob::Running };
        self.state.confirm = 0.0;
        self.top_mut().1 = 0.0;
        self.log(format!("Root · {} · {}", tool.name(), match &task {
            RootTask::Check => "GitHub",
            RootTask::Export => "APK",
            RootTask::Apply { source: RootSource::Restore, .. } => "restore init_boot",
            RootTask::Apply { .. } => "patch init_boot",
        }));
        self.refresh();
        vec![Effect::Root(tool, task)]
    }

    pub fn root_ended(&mut self, result: Result<String, String>, now: u64) {
        self.log(format!("Root · {}", result.as_ref().unwrap_or_else(|e| e)));
        self.state.root_job = match result {
            Ok(version) if self.state.root_job == RootJob::Checking => {
                self.state.root.latest = Some(version.clone());
                self.state.root.source = RootSource::Online(version);
                RootJob::Idle
            }
            Ok(backup) => RootJob::Done(backup),
            Err(message) => RootJob::Failed(message),
        };
        if self.display_on() {
            self.stir(now);
        } else {
            self.wake(now);
        }
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn choosing_a_release_or_a_restore_does_not_start_a_write() {
        let (f, mut i) = (fonts(), info());
        i.slot = Some(Slot::B);
        let tool = RootTool::SukiSu;
        let mut app = App::new(Screen::Root, W, H, PPD);
        app.state.data = Data::Open;
        app.state.framework = Framework::Installed(tool);
        tap(&mut app, &f, &i, Action::Open(Screen::RootInstall(tool)));
        assert_eq!(tap(&mut app, &f, &i, Action::RootOnline), [Effect::Root(tool, RootTask::Check)]);
        app.root_ended(Ok("v3.0.0".into()), 0);
        assert_eq!(app.state.root.source, RootSource::Online("v3.0.0".into()));
        assert!(tap(&mut app, &f, &i, Action::RootRestore).is_empty());
        assert_eq!(app.state.root.source, RootSource::Restore);
        app.back(1);
        assert_eq!(app.state.root, RootChoice::default());
    }

    #[test]
    fn only_a_swipe_on_the_selected_tool_can_start_one_job() {
        for tool in RootTool::ALL {
            let (f, mut i) = (fonts(), info());
            i.slot = Some(Slot::A);
            let mut app = App::new(Screen::Advanced, W, H, PPD);
            tap(&mut app, &f, &i, Action::Open(Screen::Root));
            tap(&mut app, &f, &i, Action::Open(Screen::RootInstall(tool)));
            app.state.data = Data::Locked {
                user: 0,
                keys: Keys::Digits,
                checking: false,
            };
            assert!(app.confirmed(Confirm::Root(tool), 1).is_empty());
            app.state.data = Data::Open;
            app.state.framework = Framework::Stock;
            app.refresh();
            app.frame(&f, &i);
            let end = app.max_scroll();
            scroll_to(&mut app, &f, end, 0);
            assert_eq!(swipe(&mut app, &f, &i, Confirm::Root(tool)), vec![Effect::Root(tool, RootTask::Apply { source: RootSource::Bundled, kmi: None })]);
            assert!(app.confirmed(Confirm::Root(tool), 2).is_empty());
            assert!(app.back(3).is_empty());
            assert_eq!(app.screen(), Screen::RootInstall(tool));
            app.root_ended(Err("test".into()), 4);
            app.back(5);
            assert_eq!(app.screen(), Screen::Root);
            assert_eq!(app.state.root_job, RootJob::Idle);
        }
    }
}
