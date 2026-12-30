//! The stock list and confirmation slider are shared with the other tools.
use super::*;
use crate::app::{Change, Framework, MODULES_PER_PAGE, ModuleRow, RootJob, RootSource, RootTool, HONGKONG_KMI};

fn manage(l: Lang) -> &'static str {
    l.among("模块管理", "模組管理", "Manage modules")
}

pub(super) fn choices(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let status = match cx.state.framework {
        Framework::Unknown => l.among("未识别", "未識別", "Unknown"),
        Framework::Stock => l.among("原厂 init_boot", "原廠 init_boot", "Stock init_boot"),
        Framework::Installed(tool) => tool.name(),
    };
    let tools = widgets::list(
        &mut c,
        t,
        f,
        top,
        &[
            Row::new(l.among("当前槽位 Root", "目前插槽 Root", "Current Root"))
                .icon(BLUE, Icon::Shield)
                .trail(Trail::Text(status)),
            Row::new(manage(l)).icon(PURPLE, Icon::Layers),
        ],
    );
    let mut out = hits(&tools.rows[1..], &[Action::Open(Screen::Modules)]);
    let y = widgets::section(&mut c, t, f, tools.bottom, l.among("安装 Root", "安裝 Root", "Install Root"));
    let rows = RootTool::ALL.map(|tool| Row::new(tool.name()).trail(Trail::Value(tool.version())));
    let list = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&list.rows, &RootTool::ALL.map(|tool| Action::Open(Screen::RootInstall(tool)))));
    let note = l.among(
        "切换方案前请先恢复原厂 init_boot。系统更新后不会自动安装 Root。",
        "切換方案前請先還原原廠 init_boot。系統更新後不會自動安裝 Root。",
        "Restore the stock init_boot before changing tools. Updates never trigger Root installation.",
    );
    let y = widgets::footnote(&mut c, t, f, list.bottom, note);
    Frame::new(t, fit(c, t, y), out, "Root", top)
}

fn locked(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let row = Row::new(l.pick(texts::page::DECRYPT))
        .icon(BLUE, Icon::Lock)
        .subtitle(l.pick(texts::decrypt::NEEDED));
    let list = widgets::list(&mut c, t, f, top, &[row]);
    Frame::new(t, c, hits(&list.rows, &[Action::Open(Screen::Decrypt)]), manage(l), top)
}

fn status(l: Lang, row: &ModuleRow) -> &'static str {
    if row.pending {
        l.among("待生效", "待生效", "Pending")
    } else if row.removing {
        l.among("待卸载", "待解除安裝", "Removing")
    } else if row.enabled {
        l.among("已启用", "已啟用", "Enabled")
    } else {
        l.among("已停用", "已停用", "Disabled")
    }
}

pub(super) fn modules(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    if s.data != Data::Open {
        return locked(cx);
    }
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let tools = widgets::list(
        &mut c,
        t,
        f,
        top,
        &[Row::new(l.among("刷新列表", "重新整理", "Refresh"))
            .icon(BLUE, Icon::Restore)
            .trail(Trail::None)],
    );
    let mut out = hits(&tools.rows, &[Action::RefreshModules]);
    let modules = &s.modules;
    let mut y = tools.bottom;
    if let Some(error) = &modules.error {
        y = widgets::paragraph(&mut c, t, f, y, error);
    } else if modules.rows.is_empty() {
        let empty = l.among("没有找到模块", "找不到模組", "No modules found");
        y = widgets::footnote(&mut c, t, f, y, empty);
    } else {
        let first = modules.page * MODULES_PER_PAGE;
        let count = modules.rows.len();
        let n = count.div_ceil(MODULES_PER_PAGE);
        let label = format!("{} · {count}", l.among("全部模块", "全部模組", "All modules"));
        y = widgets::section(&mut c, t, f, y, &label);
        let rows: Vec<_> = modules
            .rows
            .iter()
            .skip(first)
            .take(MODULES_PER_PAGE)
            .map(|row| {
                let detail = if row.info.version.is_empty() {
                    &row.info.id
                } else {
                    &row.info.version
                };
                Row::new(&row.info.name).subtitle(detail).trail(Trail::Value(status(l, row)))
            })
            .collect();
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(list.rows.iter().enumerate().map(|(i, &rect)| Hit {
            rect,
            action: Action::Module(first + i),
        }));
        y = list.bottom;
        if n > 1 {
            let mut controls = Vec::new();
            let mut actions = Vec::new();
            if modules.page > 0 {
                controls.push(Row::new(l.among("上一页", "上一頁", "Previous page")));
                actions.push(Action::ModulePage(modules.page - 1));
            }
            if modules.page + 1 < n {
                controls.push(Row::new(l.among("下一页", "下一頁", "Next page")));
                actions.push(Action::ModulePage(modules.page + 1));
            }
            let list = widgets::list(&mut c, t, f, y + t.m.card_gap, &controls);
            out.extend(hits(&list.rows, &actions));
            y = list.bottom;
        }
    }
    let note = l.among(
        "点按模块查看详情。更改会在下次启动系统时生效。",
        "點按模組檢視詳情。變更會在下次啟動系統時生效。",
        "Tap a module for details. Changes take effect on the next Android boot.",
    );
    y = widgets::footnote(&mut c, t, f, y, note);
    Frame::new(t, fit(c, t, y), out, manage(l), top)
}

pub(super) fn module_info(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    if s.data != Data::Open {
        return locked(cx);
    }
    let top = t.m.content_top;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let Some(row) = s.modules.selected() else {
        let gone = l.among(
            "模块已更改，请返回刷新。",
            "模組已變更，請返回重新整理。",
            "Module changed. Go back to refresh.",
        );
        let y = widgets::paragraph(&mut c, t, f, top, s.modules.error.as_deref().unwrap_or(gone));
        return Frame::new(t, fit(c, t, y), out, manage(l), top);
    };
    let info = &row.info;
    let title = Row::new(&info.name).subtitle(&info.id).trail(Trail::Text(status(l, row)));
    let mut y = widgets::list(&mut c, t, f, top, &[title]).bottom;
    if row.editable {
        let mut rows = Vec::new();
        let mut actions = Vec::new();
        if !row.removing {
            rows.push(Row::new(l.among("启用模块", "啟用模組", "Enable module")).trail(Trail::Switch(row.enabled)));
            actions.push(Action::ChangeModule(Change::Enable(!row.enabled)));
        }
        let remove = if row.removing {
            Row::new(l.among("撤销卸载", "取消解除安裝", "Cancel removal")).icon(BLUE, Icon::Restore)
        } else {
            Row::new(l.among("卸载模块", "解除安裝模組", "Uninstall module")).icon(RED, Icon::Wipe)
        };
        rows.push(remove.trail(Trail::None));
        actions.push(Action::ChangeModule(Change::Remove(!row.removing)));
        let list = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
        out.extend(hits(&list.rows, &actions));
        y = list.bottom;
    }
    let note = if row.pending {
        l.among(
            "等待系统启动后完成安装，当前只读。",
            "等待系統啟動後完成安裝，目前唯讀。",
            "Read-only until Android applies the pending installation.",
        )
    } else if !row.editable {
        l.among(
            "涉及启动缓存或模块镜像，请使用系统管理器。",
            "涉及啟動快取或模組映像，請使用系統管理器。",
            "Managed by Android due to boot files, cache or a module image.",
        )
    } else {
        l.among(
            "重启进入系统后生效。卸载前可以撤销。",
            "重新啟動進入系統後生效。解除安裝前可以取消。",
            "Applied on the next Android boot. Removal can be cancelled until then.",
        )
    };
    y = widgets::footnote(&mut c, t, f, y, note);
    let folder = if row.pending { "modules_update" } else { "modules" };
    let path = format!("/data/adb/{folder}/{}", info.id);
    let facts = [
        (l.among("版本", "版本", "Version"), info.version.clone()),
        (l.among("作者", "作者", "Author"), info.author.clone()),
    ];
    y = widgets::info_card(&mut c, t, f, y + t.m.card_gap, &facts);
    y = widgets::footnote(&mut c, t, f, y, &path);
    if !info.description.is_empty() {
        y = widgets::paragraph(&mut c, t, f, y, &info.description);
    }
    Frame::new(t, fit(c, t, y), out, manage(l), top)
}

pub(super) fn install(cx: &Ctx, tool: RootTool) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let target = format!("init_boot{}", cx.info.slot.map_or("?", |slot| slot.suffix()));
    let source = &s.root.source;
    let restore = *source == RootSource::Restore;
    let same = s.framework == Framework::Installed(tool);
    let mut y = top;
    match &s.root_job {
        RootJob::Idle => {
            let bundled = l.among("内置版本", "內建版本", "Bundled version");
            let mut rows = vec![Row::new(bundled).trail(Trail::CheckValue(tool.version(), Some(*source == RootSource::Bundled)))];
            let mut actions = vec![Action::RootBundled];
            if tool != RootTool::Magisk {
                let latest = s.root.latest.as_deref().unwrap_or("GitHub");
                let online = l.among("检查并选用新版", "檢查並選用新版", "Check for updates");
                rows.push(Row::new(online).trail(Trail::CheckValue(latest, Some(matches!(source, RootSource::Online(_))))));
                actions.push(Action::RootOnline);
                let kmi = if s.root.manual_kmi { HONGKONG_KMI } else { l.among("自动 · 6.18", "自動 · 6.18", "Auto · 6.18") };
                rows.push(Row::new("KMI").trail(Trail::Choice(kmi)));
                actions.push(Action::RootKmi);
                let ko = match source {
                    RootSource::Local(path) => std::path::Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path),
                    _ => ".ko",
                };
                rows.push(Row::new(l.pick(texts::local::LOCAL_MODULE)).trail(Trail::Value(ko)));
                actions.push(Action::Open(Screen::ChooseKo(Place::Storage)));
                if s.usb_drive.is_some() {
                    rows.push(Row::new(l.pick(texts::place::USB_DRIVE)).trail(Trail::Value(".ko")));
                    actions.push(Action::Open(Screen::ChooseKo(Place::UsbDrive)));
                }
            }
            if same {
                rows.push(Row::new(l.among("从备份恢复原厂镜像", "從備份還原原廠映像檔", "Restore stock backup")).trail(Trail::Check(restore)));
                actions.push(Action::RootRestore);
            }
            rows.push(Row::new(l.among("导出内置管理器", "匯出內建管理員", "Export bundled manager")).trail(Trail::Value("APK")));
            actions.push(Action::ExportManager);
            let list = widgets::list(&mut c, t, f, y, &rows);
            out.extend(hits(&list.rows, &actions));
            let warning = if restore {
                l.among("将写回当前槽位的原厂备份，保留模块文件。", "將寫回目前插槽的原廠備份，保留模組檔案。", "Restore this slot's stock backup. Module files are kept.")
            } else if matches!(source, RootSource::Local(_)) {
                l.among("仅使用可信的 6.18 4K 模块，来源和兼容性需自行确认。", "僅使用可信的 6.18 4K 模組，請確認相容性。", "Use a trusted 6.18 4K module. Check its source and compatibility.")
            } else {
                l.among("原厂备份和管理器保存在 Download/Skyward。写入中断可能导致无法启动。",
                    "原廠備份和管理員儲存於 Download/Skyward。寫入中斷可能導致無法啟動。",
                    "Stock backup and APK in Download/Skyward. Interrupting a write can prevent boot.")
            };
            y = widgets::footnote(&mut c, t, f, list.bottom, &format!("{target} · {warning}"));
            if s.data != Data::Open {
                let unlock = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::page::DECRYPT))]);
                out.extend(hits(&unlock.rows, &[Action::Open(Screen::Decrypt)]));
                y = unlock.bottom;
            } else if cx.info.slot.is_some() && (same || s.framework == Framework::Stock) {
                let which = Confirm::Root(tool);
                let (label, danger) = confirm_label(which, s);
                let rect = widgets::confirm(&mut c, t, f, y + t.m.dp(20.0), label, danger, s.confirm);
                y = rect.y + rect.h;
                out.push(Hit { rect, action: Action::Confirm(which) });
            } else {
                let note = l.among("请确认槽位和系统版本，切换方案前先恢复原厂镜像。", "請確認插槽和系統版本，切換前先還原原廠映像檔。",
                    "Check slot and OS version. Restore stock before switching tools.");
                y = widgets::footnote(&mut c, t, f, y, note);
            }
        }
        RootJob::Checking | RootJob::Running => {
            let text = if s.root_job == RootJob::Checking {
                l.among("正在检查新版", "正在檢查新版", "Checking GitHub")
            } else if s.root.exported {
                l.among("正在导出管理器", "正在匯出管理員", "Exporting manager")
            } else {
                l.among("处理中，请勿重启", "處理中，請勿重新啟動", "Working. Do not reboot.")
            };
            y = widgets::progress_card(&mut c, t, f, y, text, &target, None);
        }
        RootJob::Done(detail) | RootJob::Failed(detail) => {
            let status = if matches!(s.root_job, RootJob::Failed(_)) {
                l.among("操作失败", "操作失敗", "Operation failed")
            } else if s.root.exported {
                l.among("已导出管理器", "已匯出管理員", "Manager exported")
            } else if restore {
                l.among("已恢复并校验原厂镜像", "已還原並驗證原廠映像檔", "Stock image restored and verified")
            } else {
                l.among("已校验镜像。重启后请安装管理器。", "已驗證映像檔。重新啟動後請安裝管理員。", "Image verified. Install the manager after reboot.")
            };
            y = widgets::paragraph(&mut c, t, f, y, &format!("{status}\n{detail}"));
            let done = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::common::DONE)).trail(Trail::None)]);
            out.extend(hits(&done.rows, &[Action::Back]));
            y = done.bottom;
        }
    }
    Frame { back: !s.root_job.busy(), ..Frame::new(t, fit(c, t, y), out, tool.name(), top) }
}
