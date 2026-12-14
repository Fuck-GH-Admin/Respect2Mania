use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};
use egui_file_dialog::FileDialogLabels;
use std::{env, fs, path::PathBuf, sync::OnceLock};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Language {
    English,
    Chinese,
}

static LANGUAGE: OnceLock<Language> = OnceLock::new();

fn from_locale(locale: &str) -> Language {
    match locale.split(['_', '-', '.', '@']).next() {
        Some(language) if language.eq_ignore_ascii_case("zh") => Language::Chinese,
        _ => Language::English,
    }
}

#[cfg(not(windows))]
fn system_language() -> Language {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|key| env::var(key).ok())
        .find(|locale| !locale.is_empty())
        .map_or(Language::English, |locale| from_locale(&locale))
}

#[cfg(windows)]
fn system_language() -> Language {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }

    // A Windows LANGID stores the primary language in the low ten bits.
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03ff;
    if primary == 0x04 {
        Language::Chinese
    } else {
        Language::English
    }
}

#[cfg(not(windows))]
fn cjk_fonts() -> [(PathBuf, u32); 5] {
    [
        (
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".into(),
            2,
        ),
        (
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc".into(),
            2,
        ),
        (
            "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf".into(),
            0,
        ),
        ("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc".into(), 0),
        (
            "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf".into(),
            0,
        ),
    ]
}

#[cfg(windows)]
fn cjk_fonts() -> [(PathBuf, u32); 2] {
    let fonts = env::var_os("WINDIR")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
        .join("Fonts");
    [(fonts.join("msyh.ttc"), 0), (fonts.join("simsun.ttc"), 0)]
}

pub fn initialize(ctx: &Context) {
    let language = env::var("RESPECT2MANIA_LANGUAGE")
        .ok()
        .filter(|setting| !setting.is_empty())
        .map_or_else(system_language, |setting| from_locale(&setting));
    let font = cjk_fonts().into_iter().find_map(|(path, index)| {
        fs::read(path).ok().map(|bytes| FontData {
            index,
            ..FontData::from_owned(bytes)
        })
    });
    let available_language = if let Some(font) = font {
        let mut fonts = FontDefinitions::default();
        let name = "system-cjk";
        fonts.font_data.insert(name.into(), font.into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.into());
        }
        ctx.set_fonts(fonts);
        language
    } else {
        Language::English
    };
    let _ = LANGUAGE.set(available_language);
}

pub fn chinese() -> bool {
    LANGUAGE.get() == Some(&Language::Chinese)
}

pub fn tr(english: &'static str, chinese_text: &'static str) -> &'static str {
    if chinese() {
        chinese_text
    } else {
        english
    }
}

macro_rules! tr_format {
    ($english:literal, $chinese:literal $(, $value:expr)* $(,)?) => {
        if $crate::locale::chinese() {
            format!($chinese $(, $value)*)
        } else {
            format!($english $(, $value)*)
        }
    };
}

pub(crate) use tr_format;

pub fn file_dialog_labels() -> FileDialogLabels {
    if !chinese() {
        return FileDialogLabels::default();
    }

    FileDialogLabels {
        title_select_directory: "选择目录".into(),
        title_select_file: "打开文件".into(),
        title_select_multiple: "选择多个文件".into(),
        title_save_file: "保存文件".into(),
        cancel: "取消".into(),
        overwrite: "覆盖".into(),
        reload: "⟲ 刷新".into(),
        working_directory: "↗ 转到工作目录".into(),
        show_hidden: "显示隐藏文件".into(),
        show_system_files: "显示系统文件".into(),
        heading_pinned: "已固定".into(),
        heading_places: "常用位置".into(),
        heading_devices: "设备".into(),
        heading_removable_devices: "可移动设备".into(),
        home_dir: "主目录".into(),
        desktop_dir: "桌面".into(),
        documents_dir: "文档".into(),
        downloads_dir: "下载".into(),
        audio_dir: "音乐".into(),
        pictures_dir: "图片".into(),
        videos_dir: "视频".into(),
        pin_folder: "固定文件夹".into(),
        unpin_folder: "取消固定".into(),
        rename_pinned_folder: "重命名".into(),
        selected_directory: "所选目录".into(),
        selected_file: "所选文件".into(),
        selected_items: "所选项目".into(),
        file_name: "文件名".into(),
        file_filter_all_files: "所有文件".into(),
        save_extension_any: "不限".into(),
        open_button: "打开".into(),
        save_button: "保存".into(),
        cancel_button: "取消".into(),
        overwrite_file_modal_text: "已存在。要覆盖这个文件吗？".into(),
        err_empty_folder_name: "请输入目录名".into(),
        err_empty_file_name: "请输入文件名".into(),
        err_directory_exists: "已有同名目录".into(),
        err_file_exists: "已有同名文件".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_chinese_locale_names_without_matching_unrelated_languages() {
        for name in ["zh", "zh_CN.UTF-8", "zh-Hans", "ZH-SG"] {
            assert_eq!(from_locale(name), Language::Chinese);
        }
        for name in ["", "C.UTF-8", "en-US", "ja_JP.UTF-8", "fr_CA"] {
            assert_eq!(from_locale(name), Language::English);
        }
    }
}
