//! 画面上部のメニュー。並びは Tauri の標準に「アップデートを確認…」と「設定…」を加えたもので、文を設定の言語にする。

use std::sync::Mutex;

use shoherd_service::message;
use tauri::menu::{
    AboutMetadata, HELP_SUBMENU_ID, IsMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem,
    Submenu, WINDOW_SUBMENU_ID,
};
use tauri::{AppHandle, Manager, Wry};

struct AppMenu {
    items: Vec<(&'static str, MenuItemKind<Wry>)>,
    /// 今出している言語
    language: Mutex<String>,
}

/// 項目を作りながら、後で文を入れるために、文のキーと組にして覚える。
struct Builder<'a> {
    app: &'a AppHandle,
    items: Vec<(&'static str, MenuItemKind<Wry>)>,
}

/// 文のないメニューを作る。文は、設定を読んだ後に [`translate`] で入れる。
pub fn create(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let mut builder = Builder {
        app,
        items: Vec::new(),
    };
    let menu = builder.menu()?;
    app.manage(AppMenu {
        items: builder.items,
        language: Mutex::default(),
    });
    Ok(menu)
}

/// 書き換えるにはメインスレッドを待つので、その間は `language` のロックを持たない。
pub fn translate(app: &AppHandle, language: &str) -> tauri::Result<()> {
    let menu = app.state::<AppMenu>();
    {
        let mut shown = menu
            .language
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if *shown == language {
            return Ok(());
        }
        language.clone_into(&mut shown);
    }
    for (key, item) in &menu.items {
        let text = message(language, key).replace("{app}", &app.package_info().name);
        match item {
            MenuItemKind::MenuItem(item) => item.set_text(text)?,
            MenuItemKind::Submenu(item) => item.set_text(text)?,
            MenuItemKind::Predefined(item) => item.set_text(text)?,
            MenuItemKind::Check(item) => item.set_text(text)?,
            MenuItemKind::Icon(item) => item.set_text(text)?,
        }
    }
    Ok(())
}

impl Builder<'_> {
    fn menu(&mut self) -> tauri::Result<Menu<Wry>> {
        let app = self.app;
        let file = Submenu::new(app, "", true)?;
        file.append(&self.item("appMenu.closeWindow", PredefinedMenuItem::close_window)?)?;

        let view = Submenu::new(app, "", true)?;
        view.append(&self.item("appMenu.fullscreen", PredefinedMenuItem::fullscreen)?)?;

        let help = Submenu::with_id(app, HELP_SUBMENU_ID, "", true)?;
        Menu::with_items(
            app,
            &[
                &self.own()?,
                &self.keep("appMenu.file", file),
                &self.edit()?,
                &self.keep("appMenu.view", view),
                &self.window()?,
                &self.keep("appMenu.help", help),
            ],
        )
    }

    /// 左端の、アプリの名前のメニュー。名前は macOS が入れる。
    fn own(&mut self) -> tauri::Result<Submenu<Wry>> {
        let app = self.app;
        let info = app.package_info();
        let bundle = &app.config().bundle;
        let about = AboutMetadata {
            name: Some(info.name.clone()),
            version: Some(info.version.to_string()),
            copyright: bundle.copyright.clone(),
            authors: bundle.publisher.clone().map(|publisher| vec![publisher]),
            ..Default::default()
        };
        let about = PredefinedMenuItem::about(app, Some(""), Some(about))?;
        let update = MenuItem::with_id(app, "check-update", "", true, None::<&str>)?;
        let settings = MenuItem::with_id(app, "settings", "", true, Some("CmdOrCtrl+,"))?;
        let line = || PredefinedMenuItem::separator(app);
        Submenu::with_items(
            app,
            &info.name,
            true,
            &[
                &self.keep("appMenu.about", about),
                &self.keep("appMenu.checkUpdate", update),
                &line()?,
                &self.keep("appMenu.settings", settings),
                &line()?,
                &self.item("appMenu.services", PredefinedMenuItem::services)?,
                &line()?,
                &self.item("appMenu.hide", PredefinedMenuItem::hide)?,
                &self.item("appMenu.hideOthers", PredefinedMenuItem::hide_others)?,
                &line()?,
                &self.item("appMenu.quit", PredefinedMenuItem::quit)?,
            ],
        )
    }

    fn edit(&mut self) -> tauri::Result<Submenu<Wry>> {
        let edit = Submenu::with_items(
            self.app,
            "",
            true,
            &[
                &self.item("appMenu.undo", PredefinedMenuItem::undo)?,
                &self.item("appMenu.redo", PredefinedMenuItem::redo)?,
                &PredefinedMenuItem::separator(self.app)?,
                &self.item("appMenu.cut", PredefinedMenuItem::cut)?,
                &self.item("appMenu.copy", PredefinedMenuItem::copy)?,
                &self.item("appMenu.paste", PredefinedMenuItem::paste)?,
                &self.item("appMenu.selectAll", PredefinedMenuItem::select_all)?,
            ],
        )?;
        Ok(self.keep("appMenu.edit", edit))
    }

    fn window(&mut self) -> tauri::Result<Submenu<Wry>> {
        let window = Submenu::with_id_and_items(
            self.app,
            WINDOW_SUBMENU_ID,
            "",
            true,
            &[
                &self.item("appMenu.minimize", PredefinedMenuItem::minimize)?,
                &self.item("appMenu.zoom", PredefinedMenuItem::maximize)?,
                &PredefinedMenuItem::separator(self.app)?,
                &self.item("appMenu.closeWindow", PredefinedMenuItem::close_window)?,
            ],
        )?;
        Ok(self.keep("appMenu.window", window))
    }

    fn item(
        &mut self,
        key: &'static str,
        create: fn(&AppHandle, Option<&str>) -> tauri::Result<PredefinedMenuItem<Wry>>,
    ) -> tauri::Result<PredefinedMenuItem<Wry>> {
        Ok(self.keep(key, create(self.app, Some(""))?))
    }

    fn keep<T: IsMenuItem<Wry>>(&mut self, key: &'static str, item: T) -> T {
        self.items.push((key, item.kind()));
        item
    }
}
