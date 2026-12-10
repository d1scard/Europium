//! The properties editor at the top of a note (`.metadata-container`):
//! one row per property with a type icon, its key and a value field that
//! suits its type, plus "Add property". Edits are written straight back to
//! the frontmatter.

use super::icons::{self, Icon};
use super::theme::{self, Palette};
use super::Workspace;
use europium::i18n::tr;
use europium::links::PropValue;
use europium::props::{self, Kind};
use egui::{Color32, FontId, Id, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

const ROW: f32 = 30.0;

fn id(path: &str, what: &str, i: usize) -> Id {
    super::groups::pane_id(("prop", path, what, i))
}

/// The vault's property types (`types.json`).
pub fn types(ws: &Workspace) -> serde_json::Value {
    ws.plugin_settings("types.json")
}

fn set_type(ws: &mut Workspace, key: &str, kind: Kind) {
    let r = europium::config::edit_object(&ws.vault.config_dir().join("types.json"), |m| {
        let t = m.entry("types").or_insert_with(|| serde_json::json!({}));
        if !t.is_object() {
            *t = serde_json::json!({});
        }
        t[key] = serde_json::Value::String(kind.key().into());
    });
    if let Err(e) = r {
        ws.notice(format!("Could not save settings: {e}"));
    }
}

/// A value converted to another type.
fn convert(v: &PropValue, to: Kind) -> PropValue {
    let items = v.items();
    if to.is_list() {
        PropValue::List(items)
    } else {
        let s = items.join(", ");
        PropValue::Text(match to {
            Kind::Checkbox => (s == "true").to_string(),
            Kind::Number => s.parse::<f64>().map(|_| s.clone()).unwrap_or_default(),
            _ => s,
        })
    }
}

/// Draw the properties of `text` (a note at `path`); returns the new text
/// when something was edited.
pub fn block(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, text: &str) -> Option<String> {
    block_in(ui, ws, p, path, text, "")
}

/// The properties block, its widgets told apart from other copies of the
/// same note's (the sidebar's, beside the editor's) by `scope`.
pub fn block_in(ui: &mut Ui, ws: &mut Workspace, p: &Palette, path: &str, text: &str, scope: &str) -> Option<String> {
    let note = path;
    let mut open: Option<String> = None;
    let scoped = format!("{scope}{path}");
    let path = scoped.as_str();
    let mut list = props::read(text)?;
    let before = list.clone();
    let types = types(ws);
    let mut retype: Option<(usize, Kind)> = None;
    let mut remove: Option<usize> = None;
    let label_w = 9.0 * 14.0;
    let width = ui.available_width();

    ui.add_space(4.0);
    ui.label(RichText::new(tr("Properties")).color(p.text_normal).size(theme::UI_SMALL + 3.0).strong());
    ui.add_space(6.0);
    let before_rows = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 2.0;
    for i in 0..list.len() {
        let (key, value) = list[i].clone();
        let kind = props::kind_of(&key, &value, &types);
        let (row, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
        let hovered = ui.rect_contains_pointer(row);
        if hovered {
            ui.painter().rect_filled(row, 4.0, p.hover);
        }
        // Icon and key; right-click for the type menu.
        let icon_r = Rect::from_min_size(pos2(row.left() + 6.0, row.center().y - 8.0), vec2(16.0, 16.0));
        let head = Rect::from_min_max(row.min, pos2(row.left() + label_w, row.bottom()));
        let hr = ui.interact(icon_r.expand(4.0), id(path, "icon", i), Sense::click());
        icons::paint(ui.painter(), icon_r, Icon::Named(kind.icon()), p.text_muted);
        hr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{key} property menu")));
        let menu = |ui: &mut Ui, retype: &mut Option<(usize, Kind)>, remove: &mut Option<usize>| {
            ui.set_min_width(180.0);
            ui.menu_button(tr("Property type"), |ui| {
                for (k, label) in Kind::MENU {
                    if ui.add(egui::Button::selectable(k == kind, tr(label))).clicked() {
                        *retype = Some((i, k));
                        ui.close();
                    }
                }
            });
            ui.separator();
            if ui.button(tr("Remove")).clicked() {
                *remove = Some(i);
                ui.close();
            }
        };
        egui::Popup::menu(&hr).show(|ui| menu(ui, &mut retype, &mut remove));
        let kid = id(path, "key", i);
        let mut buf: String = ui.data(|d| d.get_temp(kid)).unwrap_or_else(|| key.clone());
        let key_rect = Rect::from_min_max(pos2(icon_r.right() + 6.0, row.top() + 3.0), pos2(head.right() - 4.0, row.bottom() - 3.0));
        let kr = ui.put(
            key_rect,
            egui::TextEdit::singleline(&mut buf).id(kid.with("edit")).frame(egui::Frame::NONE).font(theme::body(theme::UI_SMALL + 1.0)).text_color(p.text_muted).align(egui::Align2::LEFT_CENTER),
        );
        let kr = kr.accessible_name(format!("Property name: {key}"));
        kr.context_menu(|ui| menu(ui, &mut retype, &mut remove));
        if kr.has_focus() {
            ui.data_mut(|d| d.insert_temp(kid, buf.clone()));
        } else {
            ui.data_mut(|d| d.remove::<String>(kid));
        }
        if kr.lost_focus() {
            let new = buf.trim().to_string();
            if !new.is_empty() && new != key && !list.iter().any(|(k, _)| k.eq_ignore_ascii_case(&new)) {
                list[i].0 = new;
            }
        }
        // The value.
        let vr = Rect::from_min_max(pos2(head.right(), row.top() + 3.0), pos2(row.right() - 4.0, row.bottom() - 3.0));
        let mut vui = ui.new_child(egui::UiBuilder::new().max_rect(vr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        vui.set_clip_rect(vr.intersect(ui.clip_rect()));
        if let Some(v) = value_field(&mut vui, ws, p, path, i, kind, &value, &key, &mut open) {
            list[i].1 = v;
            if types["types"][&key].is_null() && !matches!(kind, Kind::Tags | Kind::Aliases) {
                set_type(ws, &key, kind);
            }
        }
    }
    if let Some(l) = open {
        if europium::links::is_external_url(&l) {
            ws.actions.push(super::Action::OpenExternal(l));
        } else {
            let new_tab = ui.input(|i| i.modifiers.command);
            ws.actions.push(super::Action::OpenLink { linktext: l, source: note.to_string(), new_tab });
        }
    }
    // "Add property": a new row whose key is typed first.
    let aid = id(path, "adding", 0);
    if std::mem::take(&mut ws.editor.add_property) {
        ui.data_mut(|d| d.insert_temp(aid, String::new()));
    }
    let adding: Option<String> = ui.data(|d| d.get_temp(aid));
    if let Some(mut buf) = adding {
        let (row, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
        icons::paint(ui.painter(), Rect::from_min_size(pos2(row.left() + 6.0, row.center().y - 8.0), vec2(16.0, 16.0)), Icon::Named("text"), p.text_muted);
        let te = egui::TextEdit::singleline(&mut buf).id(aid.with("edit")).frame(egui::Frame::NONE).hint_text(tr("Key")).font(theme::body(theme::UI_SMALL + 1.0)).align(egui::Align2::LEFT_CENTER);
        let r = ui.put(Rect::from_min_max(pos2(row.left() + 28.0, row.top() + 3.0), pos2(row.left() + label_w - 4.0, row.bottom() - 3.0)), te).accessible_name(tr("Key"));
        if !r.has_focus() && !r.lost_focus() {
            r.request_focus();
        }
        if r.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(aid));
            let k = buf.trim().to_string();
            if !k.is_empty() && !list.iter().any(|(x, _)| x.eq_ignore_ascii_case(&k)) {
                list.push((k, PropValue::Text(String::new())));
                ui.memory_mut(|m| m.request_focus(id(path, "value", list.len() - 1)));
            }
        } else {
            ui.data_mut(|d| d.insert_temp(aid, buf));
        }
    }
    let (add, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    let ar = ui.interact(Rect::from_min_size(add.min, vec2(140.0, ROW)), id(path, "add", 0), Sense::click());
    let c = if ar.hovered() { p.text_normal } else { p.text_muted };
    if ar.hovered() {
        ui.painter().rect_filled(ar.rect, 4.0, p.hover);
    }
    icons::paint(ui.painter(), Rect::from_min_size(pos2(add.left() + 6.0, add.center().y - 8.0), vec2(16.0, 16.0)), Icon::Plus, c);
    ui.painter().text(pos2(add.left() + 28.0, add.center().y), egui::Align2::LEFT_CENTER, tr("Add property"), theme::body(theme::UI_SMALL + 1.0), c);
    ar.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Add property")));
    if ar.clicked() {
        ui.data_mut(|d| d.insert_temp(aid, String::new()));
    }
    ui.spacing_mut().item_spacing.y = before_rows;
    ui.add_space(8.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
    ui.add_space(12.0);

    if let Some((i, k)) = retype.filter(|(i, _)| !matches!(list[*i].1, PropValue::Other(_))) {
        let key = list[i].0.clone();
        list[i].1 = convert(&list[i].1, k);
        set_type(ws, &key, k);
    }
    if let Some(i) = remove {
        list.remove(i);
    }
    if list != before {
        let types = self::types(ws);
        // Removing the last property keeps an empty block, as the original.
        let new = if list.is_empty() { format!("---\n---\n{}", props::write(text, &list, &types)) } else { props::write(text, &list, &types) };
        return Some(new);
    }
    None
}

/// Where a property's text leads, if it is a link, and how it reads.
fn link_in(s: &str) -> Option<(String, String)> {
    let t = s.trim();
    if let Some(inner) = t.strip_prefix("[[").and_then(|r| r.strip_suffix("]]")).filter(|r| !r.contains("]]") && !r.is_empty()) {
        let (path, sub, disp) = europium::links::split_wikilink_inner(inner);
        let reads = disp.unwrap_or_else(|| format!("{path}{sub}").split('#').filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" > "));
        return Some((format!("{path}{sub}"), reads));
    }
    (europium::editing::url_len(t) == t.len() && !t.is_empty()).then(|| (t.to_string(), t.to_string()))
}

/// The value field of row `i`; returns the new value when edited.
#[allow(clippy::too_many_arguments)]
fn value_field(ui: &mut Ui, ws: &Workspace, p: &Palette, path: &str, i: usize, kind: Kind, value: &PropValue, key: &str, open: &mut Option<String>) -> Option<PropValue> {
    let font = theme::body(theme::UI_SMALL + 1.0);
    let vid = id(path, "value", i);
    // Nested values are shown, not edited.
    if let PropValue::Other(s) = value {
        ui.add(egui::Label::new(RichText::new(s).font(font).color(p.text_muted)).truncate());
        return None;
    }
    match kind {
        Kind::Checkbox => {
            let on = matches!(value, PropValue::Text(s) if s == "true");
            let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, key));
            if on {
                ui.painter().rect_filled(r, 4.0, p.accent);
                let (x, y, s) = (r.left(), r.top(), r.width());
                ui.painter().add(egui::Shape::line(vec![pos2(x + s * 0.25, y + s * 0.52), pos2(x + s * 0.43, y + s * 0.7), pos2(x + s * 0.76, y + s * 0.32)], Stroke::new(1.6, Color32::WHITE)));
            } else {
                ui.painter().rect_stroke(r, 4.0, Stroke::new(1.0, p.text_faint), egui::StrokeKind::Inside);
            }
            resp.clicked().then(|| PropValue::Text((!on).to_string()))
        }
        k if k.is_list() => {
            let items = value.items();
            let mut out = None;
            let tag = k == Kind::Tags;
            for (n, it) in items.iter().enumerate() {
                let link = link_in(it).filter(|_| !tag);
                let (gone, clicked) = pill(ui, p, &font, link.as_ref().map_or(it.as_str(), |l| &l.1), tag, link.is_some(), id(path, "pill", i * 1000 + n));
                if let Some(l) = link.filter(|_| clicked) {
                    *open = Some(l.0);
                }
                if gone {
                    let mut v = items.clone();
                    v.remove(n);
                    out = Some(PropValue::List(v));
                }
            }
            let mut buf: String = ui.data(|d| d.get_temp(vid)).unwrap_or_default();
            let r = ui.add(egui::TextEdit::singleline(&mut buf).id(vid).frame(egui::Frame::NONE).font(font).desired_width(ui.available_width().max(40.0)).hint_text(if items.is_empty() { tr("Empty") } else { String::new() })).accessible_name(key);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || buf.ends_with(',');
            let item = buf.trim().trim_end_matches(',').trim().trim_start_matches(if tag { "#" } else { "" }).to_string();
            if (enter || r.lost_focus()) && !item.is_empty() {
                let mut v = items.clone();
                if !v.contains(&item) {
                    v.push(item);
                }
                out = Some(PropValue::List(v));
                buf.clear();
                if enter {
                    r.request_focus();
                }
            }
            // Backspace in an empty field takes the last item.
            if r.has_focus() && buf.is_empty() && ui.input(|i| i.key_pressed(egui::Key::Backspace)) && !items.is_empty() && out.is_none() {
                out = Some(PropValue::List(items[..items.len() - 1].to_vec()));
            }
            ui.data_mut(|d| d.insert_temp(vid, buf));
            out
        }
        _ => {
            let mut s = match value {
                PropValue::Text(s) => s.clone(),
                PropValue::List(v) => v.join(", "),
                PropValue::Other(_) => return None,
            };
            // A link reads as one until it is edited: clicking beside it.
            if kind == Kind::Text
                && let Some((to, reads)) = link_in(&s).filter(|_| !ui.memory(|m| m.has_focus(vid)))
            {
                let r = ui.add(egui::Label::new(RichText::new(reads.as_str()).font(font).color(p.text_accent).underline()).truncate().sense(Sense::click()));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &reads));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *open = Some(to);
                }
                let (_, rest) = ui.allocate_exact_size(vec2(ui.available_width().max(0.0), ROW - 6.0), Sense::click());
                rest.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, key));
                if rest.on_hover_cursor(egui::CursorIcon::Text).clicked() {
                    ui.memory_mut(|m| m.request_focus(vid));
                }
                return None;
            }
            if matches!(kind, Kind::Date | Kind::DateTime)
                && let Some(r) = date_field(ui, ws, p, vid, kind == Kind::DateTime, &s, key, open)
            {
                return r.map(PropValue::Text);
            }
            let r = ui.add(egui::TextEdit::singleline(&mut s).id(vid).frame(egui::Frame::NONE).font(font).text_color(p.text_normal).align(egui::Align2::LEFT_CENTER).min_size(vec2(0.0, ROW - 6.0)).desired_width(ui.available_width()).hint_text(tr("Empty"))).accessible_name(key);
            // Numbers only take numbers.
            if kind == Kind::Number && !s.is_empty() && s != "-" && s.parse::<f64>().is_err() {
                return None;
            }
            r.changed().then_some(PropValue::Text(s))
        }
    }
}

/// The time a date property holds.
fn read_date(s: &str) -> Option<jiff::ZonedDateTime> {
    let t = s.trim().replace(' ', "T");
    let t = t.trim_end_matches('Z');
    let at: jiff::civil::DateTime = match t.parse() {
        Ok(d) => d,
        Err(_) => t.parse::<jiff::civil::Date>().ok()?.at(0, 0, 0, 0),
    };
    at.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()
}

/// How a date is stored.
fn write_date(t: &jiff::ZonedDateTime, time: bool) -> String {
    t.strftime(if time { "%Y-%m-%dT%H:%M:%S" } else { "%Y-%m-%d" }).to_string()
}

/// A date as the display language writes it, with a calendar to pick from
/// and a link to the day's note. None for what isn't a date; otherwise the
/// new value, if any.
#[allow(clippy::too_many_arguments)]
fn date_field(ui: &mut Ui, ws: &Workspace, p: &Palette, vid: Id, time: bool, s: &str, key: &str, open: &mut Option<String>) -> Option<Option<String>> {
    let at = read_date(s);
    if at.is_none() && !s.trim().is_empty() {
        return None;
    }
    let mut out = None;
    let font = theme::body(theme::UI_SMALL + 1.0);
    let icon = |ui: &mut Ui, what: &str, icon: &'static str, label: String| {
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        let resp = ui.interact(r, vid.with(what), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        icons::paint(ui.painter(), r.shrink(2.0), Icon::Named(icon), if resp.hovered() { p.text_normal } else { p.text_muted });
        resp
    };
    ui.spacing_mut().item_spacing.x = 4.0;
    let cal = icon(ui, "calendar", "calendar", format!("{key}: calendar"));
    egui::Popup::menu(&cal).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        if let Some(day) = calendar(ui, p, vid, at.as_ref().map(|t| t.date())) {
            let clock = at.as_ref().map_or(jiff::civil::time(0, 0, 0, 0), |t| t.time());
            out = day.to_datetime(clock).to_zoned_datetime(jiff::tz::TimeZone::system()).ok().map(|t| write_date(&t, time));
            ui.close();
        }
    });
    // Typed over as it reads; done when left.
    let typed = if time { "L, HH:mm" } else { "L" };
    let focused = ui.memory(|m| m.has_focus(vid));
    let shown = at.as_ref().map(|t| europium::moment::format(t, if focused || !time { typed } else { "L, LT" })).unwrap_or_default();
    let bid = vid.with("typed");
    let mut buf: String = ui.data(|d| d.get_temp(bid)).unwrap_or_else(|| shown.clone());
    let g = ui.painter().layout_no_wrap(if buf.is_empty() { tr("Empty") } else { buf.clone() }, font.clone(), p.text_normal);
    let w = if focused || at.is_none() { (g.size().x + 40.0).max(150.0) } else { g.size().x + 4.0 };
    let r = ui
        .add(egui::TextEdit::singleline(&mut buf).id(vid).frame(egui::Frame::NONE).font(font).text_color(p.text_normal).align(egui::Align2::LEFT_CENTER).min_size(vec2(0.0, ROW - 6.0)).desired_width(w.min(ui.available_width())).hint_text(tr("Empty")))
        .accessible_name(key);
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(bid));
        let t = buf.trim();
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || t == shown {
        } else if t.is_empty() {
            out = Some(String::new());
        } else if let Some(t) = europium::moment::parse(t, typed).or_else(|| read_date(t)) {
            out = Some(write_date(&t, time));
        }
    } else if r.has_focus() {
        // (What was there when it was entered reads the long way.)
        if !focused && time {
            buf = at.as_ref().map(|t| europium::moment::format(t, typed)).unwrap_or_default();
        }
        ui.data_mut(|d| d.insert_temp(bid, buf));
    }
    if let Some(t) = &at
        && icon(ui, "day", "link", format!("{key}: daily note")).clicked()
    {
        *open = Some(ws.daily_link(t));
    }
    Some(out.filter(|o| o != s))
}

/// A month to pick a day from.
fn calendar(ui: &mut Ui, p: &Palette, vid: Id, chosen: Option<jiff::civil::Date>) -> Option<jiff::civil::Date> {
    let today = jiff::ZonedDateTime::now().date();
    let mid = vid.with("month");
    let month = ui.data(|d| d.get_temp::<jiff::civil::Date>(mid)).unwrap_or(chosen.unwrap_or(today)).first_of_month();
    let mut go = month;
    let mut out = None;
    ui.set_width(7.0 * 30.0);
    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
    ui.horizontal(|ui| {
        let title = month.at(0, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).map(|t| europium::moment::format(&t, "MMMM YYYY")).unwrap_or_default();
        ui.label(RichText::new(title).strong().color(p.text_normal));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            for (icon, tip, by) in [(Icon::ChevronRight, "Next month", 1i64), (Icon::Named("chevron-left"), "Previous month", -1)] {
                if icons::button_sized(ui, icon, tip, p, false, 14.0).clicked() {
                    go = month.checked_add(jiff::Span::new().months(by)).unwrap_or(month);
                }
            }
        });
    });
    let (names, first) = europium::moment::week_days();
    ui.horizontal(|ui| {
        for n in &names {
            let (r, _) = ui.allocate_exact_size(vec2(30.0, 20.0), Sense::hover());
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, n, theme::body(11.0), p.text_faint);
        }
    });
    let lead = (month.weekday().to_sunday_zero_offset() as i64 - first as i64).rem_euclid(7);
    for week in 0..6i64 {
        if week * 7 - lead >= month.days_in_month() as i64 {
            break;
        }
        ui.horizontal(|ui| {
            for d in 0..7i64 {
                let Ok(day) = month.checked_add(jiff::Span::new().days(week * 7 + d - lead)) else { continue };
                let (r, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, day.to_string()));
                let picked = chosen == Some(day);
                if picked || resp.hovered() {
                    ui.painter().rect_filled(r.shrink(1.0), 4.0, if picked { p.accent } else { p.hover });
                }
                let c = if picked { Color32::WHITE } else if day == today { p.text_accent } else if day.month() == month.month() { p.text_normal } else { p.text_faint };
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, day.day().to_string(), theme::body(13.0), c);
                if resp.clicked() {
                    out = Some(day);
                }
            }
        });
    }
    ui.data_mut(|d| match out {
        Some(_) => d.remove::<jiff::civil::Date>(mid),
        None => {
            d.insert_temp(mid, go);
        }
    });
    out
}

/// The properties of `text` to look at, at a text size of `base` (canvas
/// cards).
pub fn still(ui: &mut Ui, ws: &Workspace, p: &Palette, text: &str, base: f32) {
    let Some(list) = props::read(text).filter(|l| !l.is_empty()) else { return };
    let types = types(ws);
    let k = base / 16.0;
    let font = theme::body(theme::UI_SMALL * k);
    ui.label(RichText::new(tr("Properties")).color(p.text_normal).size(base).strong());
    for (key, value) in &list {
        let kind = props::kind_of(key, value, &types);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0 * k), Sense::hover());
        let painter = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
        let mid = row.center().y;
        icons::paint(&painter, Rect::from_center_size(pos2(row.left() + 8.0 * k, mid), vec2(14.0, 14.0) * k), Icon::Named(kind.icon()), p.text_muted);
        painter.with_clip_rect(Rect::from_x_y_ranges(row.left()..=row.left() + 128.0 * k, row.y_range()).intersect(ui.clip_rect())).text(pos2(row.left() + 24.0 * k, mid), egui::Align2::LEFT_CENTER, key, font.clone(), p.text_muted);
        let mut x = row.left() + 132.0 * k;
        for item in value.items() {
            let (shown, color) = match kind {
                Kind::Checkbox => (if item == "true" { "\u{2611}".to_string() } else { "\u{2610}".to_string() }, p.text_normal),
                Kind::Date => (read_date(&item).map_or(item.clone(), |t| europium::moment::format(&t, "L")), p.text_normal),
                Kind::DateTime => (read_date(&item).map_or(item.clone(), |t| europium::moment::format(&t, "L, LT")), p.text_normal),
                Kind::Tags => (item.clone(), p.text_accent),
                _ => link_in(&item).map_or((item.clone(), p.text_normal), |l| (l.1, p.text_accent)),
            };
            x = painter.text(pos2(x, mid), egui::Align2::LEFT_CENTER, shown, font.clone(), color).right() + 12.0 * k;
        }
    }
    ui.add_space(base * 0.5);
}

/// A list item as a pill with a remove button: whether it was removed, and
/// whether it was clicked.
fn pill(ui: &mut Ui, p: &Palette, font: &FontId, text: &str, tag: bool, link: bool, pid: Id) -> (bool, bool) {
    let color = if tag || link { p.text_accent } else { p.text_normal };
    let g = ui.painter().layout_no_wrap(text.to_string(), font.clone(), color);
    // Tags are pills; other items are plain.
    let pad = if tag { 10.0 } else { 0.0 };
    let size = vec2(g.size().x + pad + 18.0, 22.0);
    let (r, whole) = ui.allocate_exact_size(size, if link { Sense::click() } else { Sense::hover() });
    let fill = if tag { p.tag_bg } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(r, 11.0, fill);
    ui.painter().galley(pos2(r.left() + pad, r.center().y - g.size().y / 2.0), g, color);
    let x = Rect::from_center_size(pos2(r.right() - 11.0, r.center().y), vec2(14.0, 14.0));
    let xr = ui.interact(x, pid, Sense::click());
    xr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {text}")));
    icons::paint(ui.painter(), x.shrink(2.0), Icon::X, if xr.hovered() { p.text_normal } else { p.text_faint });
    ui.add_space(4.0);
    (xr.clicked(), whole.clicked())
}
