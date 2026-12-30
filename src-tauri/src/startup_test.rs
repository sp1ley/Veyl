//! Smoke test the actual embedded UI without displaying or focusing a desktop window.
use super::*;
use std::time::Instant;
use uuid::Uuid;

// Keep the UI test offline and make manual and automatic requests distinguishable.
#[tauri::command(rename = "check")]
fn fixture_check(force: bool) -> serde_json::Value {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    serde_json::json!({
        "checkedAt": time,
        "appUpdate": if force { "10.0.2" } else { "10.0.1" },
        "appError": null,
        "versions": {"core":"v1.0.0","ip":"123","site":"456"}
    })
}

#[test]
#[ignore = "npm run build, then cargo test --release --features tauri/custom-protocol startup_hidden -- --ignored --nocapture"]
fn startup_hidden() {
    assert!(
        !tauri::is_dev(),
        "Run with --features tauri/custom-protocol"
    );
    let root = std::env::temp_dir().join(format!("veyl-ui-{}", Uuid::new_v4()));
    let dir = portable::data_dir(&root.join("Veyl.exe")).unwrap();
    let mut client = Client::new(dir.clone()).unwrap();
    // Simulate the handoff after UAC without requesting elevation in a test.
    client.restarted_for_tun = true;
    let text = (0..1000)
        .map(|i| {
            format!(
                "vless://{}@127.0.0.1:443?security=tls#🇩🇪%20Sample-{i}",
                Uuid::new_v4()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let parse_start = Instant::now();
    let items = profiles::parse(&text, None, "local".into()).unwrap().0;
    println!("parse 1000 VLESS = {:.1?}", parse_start.elapsed());
    assert_eq!(items.len(), 1000);
    client.write_legacy_fixture(&items).unwrap();
    portable::Settings {
        language: portable::Language::Ru,
        automatic: false,
        tun: false,
        selected: items[7].id.clone(),
        ..Default::default()
    }
    .save(&dir)
    .unwrap();
    let context = tauri::generate_context!();
    assert!(context.config().app.windows.iter().all(|w| !w.create));
    let data = dir.clone();
    let start = Instant::now();
    let (ready, result) = std::sync::mpsc::channel();
    let app=tauri::Builder::default().any_thread()
        .manage(client)
        .on_window_event(tray::window_event)
        .invoke_handler(tauri::generate_handler![tray::sync_tray,tray::tray_view,tray::tray_action,snapshot,status,preferences,save_preferences,manage,configuration,latency,read_events,clear_events,bypass::bypass_list,bypass::save_bypass,fixture_check])
        .setup(move|app|{
            tray::setup(app)?;
            assert!(app.tray_by_id("veyl").is_some());
            journal::diagnostic("[Warning] [10] timeout https://private.test/secret");
            let menu = tray::menu_window(app.handle()).initialization_script(r#"
                const menuObserver = new MutationObserver(() => {
                    const menu=document.querySelector('.trayMenu[lang="en"]');
                    if(!menu || !menu.textContent.includes('Sample-7'))return;
                    menuObserver.disconnect();
                    const buttons=menu.querySelectorAll('button');
                    if(buttons.length !== 5 || buttons[0].disabled || !buttons[1].disabled
                        || menu.scrollHeight > menu.clientHeight) return;
                    buttons[2].click();
                    setTimeout(()=>document.querySelectorAll('.trayServers button')[9]?.click(),150);
                });
                menuObserver.observe(document, {subtree:true, childList:true, attributes:true});
            "#).build()?;
            assert!(!menu.is_visible()?);
            // An isolated browser profile. Only fixture data is used.
            let view=portable::window(app,&data)?
                .visible(false).focused(false).skip_taskbar(true)
                .initialization_script(r#"
                    const readyObserver = new MutationObserver(() => {
                        const name = document.querySelector('.select strong');
                        if (name?.textContent !== 'Sample-7' || !document.querySelector('.power') ||
                            !document.querySelector('.modes button:last-child[aria-pressed=true]')) return;
                        readyObserver.disconnect();
                        (async()=>{
                          const invoke=window.__TAURI_INTERNALS__.invoke;
                          if(!document.querySelector('.winButtons')||!document.querySelector('.titleBar')) throw Error();
                          const flag=document.querySelector('.select img.flag');
                          if(!flag)throw Error();
                          await flag.decode();
                          if(!flag.naturalWidth)throw Error();
                          for(let i=0;i<60&&!document.querySelector('.delayButton .unreachable');i++)
                            await new Promise(resolve=>setTimeout(resolve,50));
                          if(!document.querySelector('.delayButton .unreachable'))throw Error();
                          const events=await invoke('read_events',{traffic:false});
                          if(!events[1].some(e=>e.source==='TCP'))throw Error();
                          if(!events[1].some(e=>e.raw && e.message.includes('private.test/secret') && e.summary==='timeout')) throw Error();
                          const manage=request=>invoke('manage',{request});
                          const group=(await manage({op:'group',id:null,name:'Local',interval:0})).group;
                          const config=JSON.stringify([{remarks:'A',outbounds:[{protocol:'freedom'}]},{remarks:'B',outbounds:[{protocol:'freedom'}]}]);
                          const r=await manage({op:'import',group,input:config,name:''});
                          if(r.count!==2)throw Error();
                          const input=await invoke('configuration',{id:r.id});
                          await manage({op:'edit',id:r.id,name:'Edited',input,target:group,copy:false});
                          await manage({op:'favorite',id:r.id});
                          const saved=await invoke('snapshot');
                          if(saved.profiles.length!==1002||!saved.profiles.some(p=>p.group==='local'&&p.name.endsWith('Sample-7')))throw Error();
                          if(!saved.profiles.some(p=>p.group===group&&p.favorite&&p.name==='Edited'))throw Error();
                          await manage({op:'remove',id:group,group:true});
                          await invoke('save_bypass',{kind:'sites', input:'Example.org'});
                          await invoke('save_bypass',{kind:'apps', input:'Discord.exe'});
                          const waitFor=async test=>{
                            for(let i=0;i<80;i++){
                              if(await test())return;
                              await new Promise(resolve=>setTimeout(resolve,25));
                            }
                            throw Error();
                          };
                          document.querySelector('nav [aria-label="Настройки"]').click();
                          await waitFor(()=>document.querySelector('#language')?.value==='ru');
                          await waitFor(()=>document.querySelector('#sites')?.value==='example.org'
                            && document.querySelector('#apps')?.value==='Discord.exe');
                          const kill=document.querySelector('[aria-label="Kill Switch"]');
                          if(kill.getAttribute('aria-checked')!=='false') throw Error();
                          kill.click();
                          const log=document.querySelector('#logLevel');
                          if(log.value!=='warning'||log.options.length!==4) throw Error();
                          log.value='error';
                          log.dispatchEvent(new Event('change',{bubbles:true}));
                          await waitFor(async()=> (await invoke('preferences')).logLevel==='error');
                          document.querySelectorAll('nav button')[0].click();
                          await waitFor(()=>document.querySelector('.modes button'));
                          document.querySelector('.modes button').click();
                          await waitFor(()=>document.querySelector('.modes button[aria-pressed=true]')===document.querySelector('.modes button'));
                          if(document.querySelector('.elevationBanner')) throw Error();
                          document.querySelectorAll('.modes button')[1].click();
                          document.querySelector('nav [aria-label="Настройки"]').click();
                          await waitFor(()=>document.querySelector('#language'));
                          const language=document.querySelector('#language');
                          language.value='en';
                          language.dispatchEvent(new Event('change',{bubbles:true}));
                          await waitFor(()=>document.documentElement.lang==='en' && document.querySelector('.routingHeading')?.textContent==='Routing');
                          await waitFor(async()=> (await invoke('preferences')).language==='en');
                          if(!document.querySelector('nav [aria-label="Settings"]'))throw Error();
                          await waitFor(async()=> (await invoke('tray_view')).name?.endsWith('Sample-9'));
                          const prefs=await invoke('preferences');
                          if(!prefs.killSwitch || prefs.selected!==(await invoke('tray_view')).selected)throw Error();
                          const auto=document.querySelector('[aria-label="Check for updates"]');
                          auto.click();
                          await waitFor(()=>document.querySelector('nav')?.textContent.includes('10.0.1'));
                          auto.click();
                          await waitFor(async()=>!(await invoke('preferences')).automatic);
                          document.querySelectorAll('nav button')[2].click();
                          await waitFor(()=>document.querySelector('.appUpdate')?.textContent.includes('10.0.1'));
                          document.querySelector('.heading button.secondary').click();
                          await waitFor(()=>document.querySelector('.appUpdate')?.textContent.includes('10.0.2'));
                          document.querySelectorAll('nav button')[1].click();
                          await waitFor(()=>Array.from(document.querySelectorAll('.entry.warn p'))
                            .some(row=>row.textContent.includes('private.test/secret')));
                          const original = URL.createObjectURL;
                          let report;
                          URL.createObjectURL = (blob) => {report=blob.text();return original(blob)};
                          HTMLAnchorElement.prototype.click=()=>{};
                          document.querySelector('.journal .heading button').click();
                          if(!(await report).includes('timeout') || (await report).includes('private.test'))throw Error();
                          document.title='Veyl-test-ready';
                        })().catch(()=>{document.title='Veyl-test-failed'});
                    });
                    readyObserver.observe(document, {subtree:true, childList:true, characterData:true});
                "#)
                .on_document_title_changed(move|_,title|{
                    if title=="Veyl-test-failed" {let _=ready.send(std::time::Duration::ZERO);}
                    if title=="Veyl-test-ready" {
                        let _ = ready.send(start.elapsed());
                    }
                })
                .build()?;
            assert!(!view.is_visible()?);
            std::thread::spawn(move || {
                if let Ok(elapsed) = result.recv_timeout(Duration::from_secs(15)) {
                    if elapsed.is_zero(){view.app_handle().exit(3);return}
                    println!("Hidden WebView2, profile snapshot and group operations = {elapsed:.1?}");
                    view.close().unwrap();
                    std::thread::sleep(Duration::from_millis(300));
                    if view.app_handle().get_webview_window("main").is_some() && matches!(view.is_visible(), Ok(false)) {
                        view.app_handle().exit(0);
                    } else {
                        view.app_handle().exit(4);
                    }
                } else {
                    view.app_handle().exit(2);
                }
            });
            Ok(())
        })
        .build(context).unwrap();
    let exit = app.run_return(|_, _| {});
    assert!(dir.join("webview/EBWebView").is_dir());
    assert!(dir.join("profiles.bin").is_file());
    assert!(dir.join("settings.json").is_file());
    let prefs = portable::Settings::load(&dir).unwrap();
    assert_eq!(prefs.language, portable::Language::En);
    assert!(prefs.tun && !prefs.automatic && prefs.selected == items[9].id);
    assert!(prefs.kill_switch && prefs.log_level == portable::LogLevel::Error);
    assert_eq!(bypass::List::Sites.load(&dir).unwrap(), ["example.org"]);
    assert_eq!(bypass::List::Apps.load(&dir).unwrap(), ["Discord.exe"]);
    for _ in 0..30 {
        if fs::remove_dir_all(&root).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(exit, 0, "The initial profile did not reach the UI");
}
