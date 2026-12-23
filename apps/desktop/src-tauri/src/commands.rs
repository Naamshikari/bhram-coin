//! What the window can ask for. Names and shapes match ui/src/api.ts.
//! Every command runs off the window's thread, so nothing freezes.
use crate::app::{ask, Core};
use crate::desk::{Act, Typed, MAX_CODE};
use crate::settings::{Change, Settings};
use crate::view::*;
use crate::State;
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_updater::UpdaterExt;

type Answer<T> = Result<T, String>;
type St<'a> = tauri::State<'a, State>;

fn on<T: Send + 'static>(s: &St<'_>, f: impl FnOnce(&mut Core) -> Answer<T> + Send + 'static) -> Answer<T> {
    s.signals.touch();
    s.signals.queued();
    let begun = s.signals.clone();
    // Counted until it starts: what the worker only looks at meanwhile stops.
    let r = s.sender().and_then(|j| ask(&j, move |c| {
        begun.begun();
        f(c)
    }));
    if r.is_err() {
        s.signals.begun();
    }
    r?
}

#[tauri::command(async)]
pub fn view(s: St<'_>) -> Answer<View> {
    on(&s, |c| Ok(c.view()))
}

#[tauri::command(async)]
pub fn touch(s: St<'_>) {
    s.signals.touch();
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    #[serde(flatten)]
    settings: Settings,
    data_dir: String,
    version: &'static str,
    platform: &'static str,
}

fn settings_view(app: &AppHandle, mut settings: Settings) -> SettingsView {
    // The system has the last word on what really starts at login.
    if let Ok(on) = app.autolaunch().is_enabled() {
        settings.start_at_login = on;
    }
    SettingsView {
        settings,
        data_dir: app.path().app_local_data_dir().map(|p| p.display().to_string()).unwrap_or_default(),
        version: env!("CARGO_PKG_VERSION"),
        platform: std::env::consts::OS,
    }
}

#[tauri::command(async)]
pub fn settings(app: AppHandle, s: St<'_>) -> Answer<SettingsView> {
    Ok(settings_view(&app, on(&s, |c| Ok(c.settings.clone()))?))
}

#[tauri::command(async)]
pub fn settings_save(app: AppHandle, s: St<'_>, change: Change) -> Answer<SettingsView> {
    let (login, zoom) = (change.start_at_login, change.zoom);
    let next = on(&s, move |c| c.settings.with(change))?;
    if let Some(on) = login {
        let a = app.autolaunch();
        let done = if on { a.enable() } else { a.disable() };
        // Removing an entry that is not there is what was wanted.
        if a.is_enabled().ok() != Some(on) {
            return Err(match done {
                Err(e) => format!("The system did not accept that: {e}"),
                Ok(()) => "The system did not accept that.".into(),
            });
        }
    }
    let saved = on(&s, move |c| c.save(next).map(|()| c.settings.clone()))?;
    if let (Some(z), Some(w)) = (zoom, app.get_webview_window("main")) {
        w.set_zoom(f64::from(z) / 100.0).map_err(|e| e.to_string())?;
    }
    Ok(settings_view(&app, saved))
}

/// While the 24 words are on the screen, other programs, a shared screen and
/// the system's own memory of the screen see an empty window.
#[tauri::command(async)]
pub fn words_shown(app: AppHandle, on: bool) -> Answer<()> {
    app.get_webview_window("main").map_or(Ok(()), |w| w.set_content_protected(on).map_err(|e| e.to_string()))
}

#[derive(Serialize)]
pub struct Words {
    words: Vec<String>,
    ask: [usize; 3],
}

#[tauri::command(async)]
pub fn wallet_words(s: St<'_>) -> Answer<Words> {
    on(&s, |c| c.desk.words().map(|(words, ask)| Words { words, ask }))
}
#[tauri::command(async)]
pub fn wallet_check(s: St<'_>, answers: Vec<String>) -> Answer<()> {
    on(&s, move |c| c.desk.check_words(&answers))
}
#[tauri::command(async)]
pub fn wallet_create(s: St<'_>, password: Typed) -> Answer<()> {
    on(&s, move |c| c.desk.create(&password.0))
}
#[tauri::command(async)]
pub fn wallet_cancel(s: St<'_>) -> Answer<()> {
    on(&s, |c| {
        c.desk.cancel_words();
        Ok(())
    })
}
#[tauri::command(async)]
pub fn wallet_restore(s: St<'_>, words: Typed, password: Typed) -> Answer<()> {
    on(&s, move |c| c.desk.restore_words(&words.0, &password.0))
}
#[tauri::command(async)]
pub fn wallet_join(s: St<'_>, parts: Vec<Typed>, password: Typed) -> Answer<()> {
    on(&s, move |c| {
        let parts: Vec<&str> = parts.iter().map(|p| p.0.as_str()).collect();
        c.desk.restore_parts(&parts, &password.0)
    })
}
#[tauri::command(async)]
pub fn wallet_unlock(s: St<'_>, password: Typed) -> Answer<()> {
    on(&s, move |c| c.desk.unlock(&password.0))
}
#[tauri::command(async)]
pub fn wallet_lock(s: St<'_>) -> Answer<()> {
    crate::app::lock_now(&s.sender()?, &s.signals)
}
/// Change to a wallet that was set aside on this computer.
#[tauri::command(async)]
pub fn wallet_switch(s: St<'_>, name: String) -> Answer<()> {
    on(&s, move |c| c.desk.switch(&name))
}
#[tauri::command(async)]
pub fn wallet_reveal(s: St<'_>, password: Typed) -> Answer<Vec<String>> {
    on(&s, move |c| c.desk.reveal(&password.0))
}
#[tauri::command(async)]
pub fn wallet_password(s: St<'_>, old: Typed, new: Typed) -> Answer<()> {
    on(&s, move |c| c.desk.change_password(&old.0, &new.0))
}
#[tauri::command(async)]
pub fn wallet_split(s: St<'_>, password: Typed, need: u8, total: u8) -> Answer<Vec<String>> {
    on(&s, move |c| c.desk.split(&password.0, need, total))
}

#[tauri::command(async)]
pub fn wallet_backup(app: AppHandle, s: St<'_>, password: Typed) -> Answer<Option<String>> {
    // Check the password before asking for a place.
    let bytes = on(&s, move |c| c.desk.backup(&password.0))?;
    let Some(to) = app.dialog().file().set_file_name("bhram-backup.bhram")
        .add_filter("BHRAM backup", &["bhram"]).blocking_save_file() else { return Ok(None) };
    let to = to.into_path().map_err(|e| e.to_string())?;
    crate::settings::write_atomic(&to, &bytes).map_err(|e| format!("The copy could not be saved there: {e}"))?;
    // Read it back: a backup that was not written is worse than none.
    if std::fs::read(&to).ok().as_deref() != Some(&bytes[..]) {
        return Err("The copy could not be read back. Try another place.".into());
    }
    Ok(Some(to.display().to_string()))
}

/// Let the person choose a file. None: they closed the file window.
fn pick(app: &AppHandle, kind: &str, ends: &[&str], max: u64) -> Answer<Option<(PathBuf, Vec<u8>)>> {
    use std::io::Read;
    let Some(p) = app.dialog().file().add_filter(kind, ends).blocking_pick_file() else { return Ok(None) };
    let p = p.into_path().map_err(|e| e.to_string())?;
    let mut b = Vec::new();
    let read = std::fs::File::open(&p).and_then(|f| f.take(max + 1).read_to_end(&mut b));
    read.map_err(|e| format!("That file could not be read: {e}"))?;
    if b.len() as u64 > max {
        return Err("That file is far too large.".into());
    }
    Ok(Some((p, b)))
}

#[tauri::command(async)]
pub fn wallet_import(app: AppHandle, s: St<'_>, password: Typed, next: Option<Typed>) -> Answer<bool> {
    let Some((_, bytes)) = pick(&app, "BHRAM backup", &["bhram"], 32 * 1024 * 1024)? else { return Ok(false) };
    on(&s, move |c| c.desk.import(&bytes, &password.0, next.as_ref().unwrap_or(&password).0.as_str()))?;
    Ok(true)
}

#[tauri::command(async)]
pub fn prepare(s: St<'_>, act: Act) -> Answer<Preview> {
    on(&s, move |c| c.prepare(&act))
}
#[tauri::command(async)]
pub fn recovery_prepare(s: St<'_>, words: Typed) -> Answer<Preview> {
    on(&s, move |c| c.desk.recover(&words.0))
}
#[tauri::command(async)]
pub fn confirm(s: St<'_>, draft: String) -> Answer<Payment> {
    on(&s, move |c| c.confirm(&draft))
}
#[tauri::command(async)]
pub fn faucet(s: St<'_>) -> Answer<Payment> {
    on(&s, |c| c.desk.faucet(crate::link::FAUCET))
}

#[tauri::command(async)]
pub fn island_look(s: St<'_>, number: String) -> Answer<Island> {
    on(&s, move |c| c.desk.island_look(&number))
}
#[tauri::command(async)]
pub fn island_approve(s: St<'_>, number: String, yes: bool) -> Answer<()> {
    on(&s, move |c| c.desk.island_approve(&number, yes))
}
#[tauri::command(async)]
pub fn island_key(s: St<'_>, fresh: bool) -> Answer<String> {
    on(&s, move |c| c.desk.island_key(fresh))
}
#[tauri::command(async)]
pub fn island_admit(s: St<'_>, seat: u8, key: String, owner: String) -> Answer<String> {
    on(&s, move |c| c.desk.island_admit(seat, &key, &owner))
}
#[derive(Serialize)]
pub struct IslandRequest {
    digits: String,
    request: Handover,
}
#[tauri::command(async)]
pub fn island_sell(s: St<'_>, amount: String) -> Answer<IslandRequest> {
    on(&s, move |c| c.desk.island_sell(&amount).map(|(digits, request)| IslandRequest { digits, request }))
}
#[tauri::command(async)]
pub fn island_pay(s: St<'_>, text: String, note: Option<String>) -> Answer<Handover> {
    on(&s, move |c| c.desk.island_pay(&text, note.as_deref()))
}
#[tauri::command(async)]
pub fn island_meet(s: St<'_>, note: String) -> Answer<Handover> {
    on(&s, move |c| c.desk.island_meet(&note))
}
#[tauri::command(async)]
pub fn island_round(s: St<'_>, sale: String) -> Answer<IslandRound> {
    on(&s, move |c| c.desk.island_round(&sale))
}
#[tauri::command(async)]
pub fn island_accept(s: St<'_>, sale: String) -> Answer<()> {
    on(&s, move |c| c.desk.island_accept(&sale))
}
#[tauri::command(async)]
pub fn island_message(s: St<'_>, text: String) -> Answer<IslandStep> {
    on(&s, move |c| c.desk.island_message(&text))
}

/// Look at a contract, or at published code, by its number.
#[tauri::command(async)]
pub fn program_look(s: St<'_>, number: String) -> Answer<ProgramView> {
    on(&s, move |c| c.desk.program(&number))
}
#[tauri::command(async)]
pub fn code_look(s: St<'_>, number: String) -> Answer<CodeView> {
    on(&s, move |c| c.desk.code(&number))
}
/// Read a contract from a ready one or, without a name, from a file.
#[tauri::command(async)]
pub fn code_open(app: AppHandle, s: St<'_>, ready: Option<String>) -> Answer<Option<CodeView>> {
    if let Some(name) = ready {
        return on(&s, move |c| c.desk.template(&name)).map(Some);
    }
    let Some((path, bytes)) = pick(&app, "BHRAM contract", &["bhs", "bhp"], MAX_CODE as u64)? else { return Ok(None) };
    let text = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bhs"));
    on(&s, move |c| c.desk.open_code(bytes, text)).map(Some)
}

#[tauri::command(async)]
pub fn live_steps(s: St<'_>, payment: String) -> Answer<Vec<crate::feed::Step>> {
    Ok(s.live.steps(&payment))
}
#[tauri::command(async)]
pub fn live_pulse(s: St<'_>) -> Answer<Vec<crate::feed::Pulse>> {
    Ok(s.live.pulses())
}

#[tauri::command(async)]
pub fn validator_key(s: St<'_>, password: Typed) -> Answer<()> {
    on(&s, move |c| c.vote_here(&password.0))
}

#[tauri::command(async)]
pub fn joint_text(s: St<'_>, payment: String) -> Answer<JointOut> {
    on(&s, move |c| c.desk.joint_text(&payment))
}
#[tauri::command(async)]
pub fn joint_look(s: St<'_>, text: String) -> Answer<JointView> {
    on(&s, move |c| c.desk.joint_look(&text))
}
#[tauri::command(async)]
pub fn joint_sign(s: St<'_>, text: String) -> Answer<JointOut> {
    on(&s, move |c| c.desk.joint_sign(&text))
}
#[tauri::command(async)]
pub fn lock_vote(s: St<'_>, password: Typed, word: String, at_ms: u64) -> Answer<()> {
    on(&s, move |c| c.lock_vote(&password.0, &word, at_ms))
}

#[derive(Serialize)]
pub struct Code {
    uri: String,
    size: usize,
    dark: String,
}
#[tauri::command(async)]
pub fn receive_code(s: St<'_>, amount: String) -> Answer<Code> {
    on(&s, move |c| c.desk.receive_code(&amount).map(|(uri, size, dark)| Code { uri, size, dark }))
}

#[tauri::command(async)]
pub fn offline_invite(s: St<'_>, amount: String) -> Answer<Handover> {
    on(&s, move |c| c.desk.offline_invite(&amount))
}
#[tauri::command(async)]
pub fn offline_message(s: St<'_>, text: String) -> Answer<OfflineStep> {
    on(&s, move |c| c.desk.offline_message(&text))
}
#[tauri::command(async)]
pub fn offline_answer(s: St<'_>, yes: bool) -> Answer<Handover> {
    on(&s, move |c| c.desk.offline_answer(yes))
}
#[tauri::command(async)]
pub fn offline_give(s: St<'_>) -> Answer<Handover> {
    on(&s, |c| c.desk.offline_give())
}
#[tauri::command(async)]
pub fn offline_stop(s: St<'_>) -> Answer<()> {
    on(&s, |c| {
        c.desk.offline_stop();
        Ok(())
    })
}

#[derive(Serialize)]
pub struct Page {
    items: Vec<Payment>,
    more: bool,
}
#[tauri::command(async)]
pub fn history(s: St<'_>, before: Option<String>) -> Answer<Page> {
    on(&s, move |c| { let (items, more) = c.history(before.as_deref()); Ok(Page { items, more }) })
}

#[tauri::command(async)]
pub fn node_help(s: St<'_>, on: bool) -> Answer<()> {
    self::on(&s, move |c| {
        let next = Settings { helping: on, ..c.settings.clone() };
        c.save(next)
    })?;
    s.set_stay(on);
    Ok(())
}
#[tauri::command(async)]
pub fn watch(s: St<'_>, address: String) -> Answer<()> {
    on(&s, move |c| c.desk.watch(&address))
}
#[tauri::command(async)]
pub fn node_retry(s: St<'_>) -> Answer<()> {
    on(&s, |c| {
        c.retry();
        Ok(())
    })
}

#[tauri::command(async)]
pub fn network_start(s: St<'_>, password: Typed) -> Answer<()> {
    on(&s, move |c| c.found(&password.0))?;
    s.set_stay(true);
    Ok(())
}
#[tauri::command(async)]
pub fn network_join(s: St<'_>, invitation: String, password: Typed) -> Answer<()> {
    on(&s, move |c| c.join(invitation.as_bytes(), &password.0))
}
/// Which network an invitation leads to, before the yes. Without a text the
/// person chooses a file. None: they closed the file window.
#[tauri::command(async)]
pub fn network_look(app: AppHandle, invitation: Option<String>) -> Answer<Option<NetworkLook>> {
    match invitation {
        Some(t) => crate::link::look(t.as_bytes()).map(Some),
        None => pick(&app, "BHRAM invitation", &["bhram"], 4 * 1024 * 1024)?.map(|(_, b)| crate::link::look(&b)).transpose(),
    }
}
#[tauri::command(async)]
pub fn network_invite(s: St<'_>) -> Answer<String> {
    on(&s, |c| c.invite())
}
#[tauri::command(async)]
pub fn network_invite_save(app: AppHandle, s: St<'_>) -> Answer<Option<String>> {
    let text = on(&s, |c| c.invite())?;
    let Some(to) = app.dialog().file().set_file_name("bhram-invitation.bhram")
        .add_filter("BHRAM invitation", &["bhram"]).blocking_save_file() else { return Ok(None) };
    let to = to.into_path().map_err(|e| e.to_string())?;
    crate::settings::write_atomic(&to, text.as_bytes()).map_err(|e| format!("The invitation could not be saved there: {e}"))?;
    Ok(Some(to.display().to_string()))
}

#[tauri::command(async)]
pub fn open_data_dir(app: AppHandle) -> Answer<()> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(program).arg(&dir).spawn().map(|_| ())
        .map_err(|_| format!("Your files are in {}", dir.display()))
}

/// A build without the owner's key cannot check who made an update, so it
/// does not look for any.
pub fn updates_configured(app: &AppHandle) -> bool {
    app.config().plugins.0.get("updater").is_some_and(|u| {
        u["pubkey"].as_str().is_some_and(|k| !k.trim().is_empty())
            && u["endpoints"].as_array().is_some_and(|e| !e.is_empty())
    })
}

/// The updater keeps the whole key file in base64; people and minisign use
/// the line after its comment.
pub fn update_key(app: &AppHandle) -> Option<String> {
    key_line(app.config().plugins.0.get("updater")?["pubkey"].as_str()?)
}
fn key_line(file: &str) -> Option<String> {
    use base64::Engine;
    let b = base64::engine::general_purpose::STANDARD.decode(file.trim()).ok()?;
    String::from_utf8(b).ok()?.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("untrusted comment")).map(Into::into)
}

async fn find(app: &AppHandle, s: &St<'_>) -> Answer<Option<tauri_plugin_updater::Update>> {
    if !updates_configured(app) {
        return Err("This copy cannot check for updates.".into());
    }
    if on(s, |c| Ok(!c.may_go_direct()))? {
        return Err("Updates are fetched directly, which would show your internet address. Choose the normal connection to check, or get the new version by hand.".into());
    }
    app.updater().map_err(|e| e.to_string())?.check().await
        .map_err(|e| format!("Could not check for updates: {e}"))
}

#[tauri::command]
pub async fn update_check(app: AppHandle, s: St<'_>) -> Answer<UpdateView> {
    let found = find(&app, &s).await?.map(|u| (u.version, u.body));
    on(&s, move |c| {
        let (version, notes) = found.unzip();
        c.updates.available = version;
        // Lines stay, tricks with direction and controls do not.
        c.updates.notes = notes.flatten().map(|n| n.lines().take(40).map(|l| bhram_wallet::request::clean_line(l, 400)).collect::<Vec<_>>().join("\n"));
        Ok(c.updates.clone())
    })
}

#[tauri::command]
pub async fn update_install(app: AppHandle, s: St<'_>) -> Answer<()> {
    let Some(u) = find(&app, &s).await? else { return Err("This is the newest version.".into()) };
    // The signature is checked before anything is replaced.
    u.download_and_install(|_, _| {}, || {}).await.map_err(|e| format!("The update was not installed: {e}"))?;
    app.restart()
}

#[cfg(test)]
mod tests {
    use base64::Engine;

    #[test]
    fn the_update_key_is_shown_as_people_check_it() {
        let file = base64::engine::general_purpose::STANDARD.encode("untrusted comment: minisign public key: 1\nRWQabc\n");
        assert_eq!(super::key_line(&file).as_deref(), Some("RWQabc"));
        assert_eq!(super::key_line(""), None);
        assert_eq!(super::key_line("not base64"), None);
    }
}

#[tauri::command(async)]
pub fn pocket_set(s: St<'_>, limit: String, large: String, wait_ms: u64) -> Answer<Option<Preview>> {
    on(&s, move |c| c.desk.pocket_set(&limit, &large, wait_ms))
}
/// Begin the wait of this draft. Nothing is signed.
#[tauri::command(async)]
pub fn wait_start(s: St<'_>, draft: String) -> Answer<()> {
    on(&s, move |c| c.desk.wait_start(&draft))
}
#[tauri::command(async)]
pub fn wait_stop(s: St<'_>, id: String) -> Answer<()> {
    on(&s, move |c| c.desk.wait_stop(&id))
}
#[tauri::command(async)]
pub fn wait_send(s: St<'_>, id: String) -> Answer<Preview> {
    on(&s, move |c| c.desk.wait_send(&id))
}
#[tauri::command(async)]
pub fn safe_words(s: St<'_>) -> Answer<Words> {
    on(&s, |c| c.desk.safe_words()).map(|(words, ask)| Words { words, ask })
}
#[tauri::command(async)]
pub fn safe_words_check(s: St<'_>, answers: Vec<String>) -> Answer<String> {
    on(&s, move |c| c.desk.safe_words_check(&answers))
}
#[tauri::command(async)]
pub fn safe_follow(s: St<'_>, address: String) -> Answer<()> {
    on(&s, move |c| c.desk.safe_follow(&address))
}
#[tauri::command(async)]
pub fn armed_ask(s: St<'_>, id: String, price: String) -> Answer<bhram_wallet::Says> {
    on(&s, move |c| c.desk.armed_ask(&id, &price))
}
#[tauri::command(async)]
pub fn armed_promise(s: St<'_>, id: String, price: String) -> Answer<Handover> {
    on(&s, move |c| c.desk.armed_promise(&id, &price))
}
#[tauri::command(async)]
pub fn armed_show(s: St<'_>, id: String) -> Answer<Handover> {
    on(&s, move |c| c.desk.armed_show(&id))
}
#[tauri::command(async)]
pub fn armed_check(s: St<'_>, id: String, price: String, text: String) -> Answer<bhram_wallet::Says> {
    on(&s, move |c| c.desk.armed_check(&id, &price, &text))
}
