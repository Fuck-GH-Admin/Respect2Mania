//! osu!mania layout and naming rules, ported from catalog.py/converter.py.
pub const DEFAULT_NAME: &str = "DJMAX Mania";
pub const REPOSITORY_URL: &str = "https://github.com/Fuck-GH-Admin/Respect2Mania";

const WIDTHS: [&[u32]; 10] = [
    &[44], &[54,54], &[43,44,43], &[54;4], &[43,43,44,43,43], &[36;6],
    &[31,31,31,30,31,31,31], &[27;8], &[24;9], &[22,21,22,21,22,22,21,22,21,22],
];
pub fn column_widths(keys: usize) -> Option<&'static [u32]> {
    keys.checked_sub(1).and_then(|i| WIDTHS.get(i).copied())
}
pub fn source_lanes(keys: usize, djmax_8k_lr: bool) -> Option<Vec<(usize,usize)>> {
    if matches!(keys,4|5|6) || (keys == 8 && djmax_8k_lr) {
        return Some((0..keys).map(|i|(keys,i)).collect());
    }
    let lanes: &[(usize,usize)] = match keys {
        1 => &[(5,2)], 2 => &[(4,1),(4,2)], 3 => &[(5,1),(5,2),(5,3)],
        7 => &[(6,0),(6,1),(6,2),(5,2),(6,3),(6,4),(6,5)],
        8 => &[(6,1),(6,0),(6,1),(6,2),(6,3),(6,4),(6,5),(6,4)],
        9 => &[(6,1),(6,0),(6,1),(6,2),(5,2),(6,3),(6,4),(6,5),(6,4)],
        10 => &[(6,0),(6,1),(6,0),(6,1),(6,2),(6,3),(6,4),(6,5),(6,4),(6,5)],
        _ => return None,
    };
    Some(lanes.to_vec())
}
pub fn component_name<'a>(category: &str, name: &'a str) -> &'a str {
    match name {
        "GearVex2" => "EXTENSION 2",
        "NoteTaptop" | "CoolbombTaptop" => "TAPSONIC TOP",
        "NoteTapsonic" | "CoolbombTapsonic" => "TAPSONIC",
        "ComboDefault" | "JudgementDefault" => "RESPECT",
        "NoteCustom" => "自定义音符",
        _ => {
            let prefix = match category {
                "gear" => "Gear", "note" => "Note", "judgement" => "Judgement",
                "combo" => "Combo", "coolbomb" => "Coolbomb", _ => "",
            };
            name.strip_prefix(prefix).filter(|s| !s.is_empty()).unwrap_or(name)
        }
    }
}
pub fn automatic_skin_name(gear: Option<&str>, note: Option<&str>, judgement: Option<&str>, combo: Option<&str>) -> String {
    let values: Vec<_> = [("gear",gear),("note",note),("judgement",judgement),("combo",combo)]
        .into_iter().filter_map(|(category,name)| name.filter(|s|!s.is_empty()).map(|s|component_name(category,s))).collect();
    if values.is_empty() { DEFAULT_NAME.to_owned() } else { values.join(" + ") }
}
pub fn skin_filename(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c <= '\u{1f}' || matches!(c,'<'|'>'|':'|'"'|'/'|'\\'|'|'|'?'|'*') {'_'} else {c}).collect();
    let trimmed = safe.trim_matches(['.',' ']);
    let mut name = if trimmed.is_empty() { DEFAULT_NAME.to_owned() } else { trimmed.to_owned() };
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
    let numbered = ["COM","LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|s| matches!(s,"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")));
    if numbered || matches!(stem.as_str(),"CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$") {
        name.insert(0,'_');
    }
    name + ".osk"
}
