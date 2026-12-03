//! Fake data to check the UI without a server (`FLUXER_DEMO=1`,
//! debug builds only).

use crate::app::State;
use crate::ui::{photos, Msg};
use serde_json::json;

pub fn load(state: &mut State) {
    let user = |id: &str, name: &str| {
        json!({ "id": id, "username": name.to_lowercase(), "global_name": name, "avatar": (id == "2").then_some("a_demo") })
    };
    photos::connect(state.images.clone(), "https://example.invalid/media");
    state.dispatch(
        "READY",
        &json!({
            "user": user("1", "Você"),
            "users": [user("2", "Ana"), user("3", "Bruno"), user("4", "Carla")],
            "relationships": [{ "id": "9", "type": 3, "user": user("9", "Helena") }],
            "private_channels": [
                { "id": "100", "type": 1, "recipients": [user("2", "Ana")], "last_message_id": "900" },
                { "id": "102", "type": 1, "recipients": [user("5", "Diego")] },
                { "id": "101", "type": 3, "name": "Financeiro", "recipients": [user("2", "Ana"), user("3", "Bruno")] },
            ],
            "guilds": [{ "id": "50", "name": "Empresa", "icon": "demo",
                "channels": [
                    { "id": "200", "type": 0, "name": "geral" },
                    { "id": "201", "type": 5, "name": "avisos", "position": 1, "last_message_id": "7" },
                    { "id": "210", "type": 4, "name": "Equipes", "position": 2 },
                    { "id": "202", "type": 0, "name": "suporte", "parent_id": "210" },
                    { "id": "203", "type": 0, "name": "vendas", "parent_id": "210", "position": 1 },
                ],
                "emojis": (70..95).map(|i| json!({ "id": i.to_string(), "name": format!("emote_{i}") })).collect::<Vec<_>>(),
                "stickers": (77..85).map(|i| json!({ "id": i.to_string(), "name": format!("figurinha {i}") })).collect::<Vec<_>>(),
                "roles": [
                    { "id": "50", "name": "@everyone", "position": 0, "hoist": true },
                    { "id": "60", "name": "Diretoria", "position": 3, "hoist": true, "color": 0xe67e22 },
                    { "id": "61", "name": "Suporte", "position": 2, "hoist": true, "color": 0x2e9e6b },
                    { "id": "62", "name": "Café", "position": 9, "hoist": false },
                ],
                "members": [
                    { "user": user("1", "Você"), "roles": ["61"] },
                    { "user": user("2", "Ana"), "roles": ["61", "60"] }, { "user": user("3", "Bruno"), "roles": ["61", "62"] },
                    { "user": user("4", "Carla"), "roles": ["60"] },
                    { "user": user("5", "Diego") }, { "user": user("6", "Elisa") }, { "user": user("7", "Fábio") },
                    { "user": user("8", "Gabriela de Albuquerque Figueiredo") },
                ],
            }],
            "presences": [{ "user": { "id": "2" }, "status": "online" }, { "user": { "id": "3" }, "status": "idle" },
                { "user": { "id": "5" }, "status": "dnd" }, { "user": { "id": "4" }, "status": "online" },
                { "user": { "id": "6" }, "status": "online" }],
            "read_states": [{ "id": "100", "last_message_id": "800", "mention_count": 2 },
                { "id": "202", "last_message_id": "1", "mention_count": 1 }],
        }),
    );
    state.handle(Msg::RosterChanged);
    state.handle(Msg::OpenChannel(Ok(json!({ "id": "101", "type": 3, "name": "Financeiro" }))));
    let message = |id: &str, author, text: &str, extra: serde_json::Value| {
        let mut m = json!({ "id": id, "channel_id": "101", "author": author, "content": text,
            "timestamp": format!("2026-01-10T12:{id}:00Z") });
        for (k, v) in extra.as_object().into_iter().flatten() {
            m[k] = v.clone();
        }
        serde_json::from_value(m).expect("demo message")
    };
    state.handle(Msg::History {
        channel: "101".into(),
        older: false,
        result: Ok(vec![
            message("10", user("2", "Ana"), "Bom dia! \u{1f600} Segue o relatório do mês.", json!({
                "attachments": [{ "id": "1", "filename": "relatorio.pdf", "size": 482133, "url": "https://example.invalid/r.pdf" }],
            })),
            message("20", user("3", "Bruno"), "Recebido \u{1f44d}\nVou conferir e retorno ainda hoje. Link: https://example.com/planilha", json!({
                "reactions": [{ "emoji": { "name": "\u{2764}" }, "count": 2, "me": true }, { "emoji": { "name": "\u{1f525}" }, "count": 1 }],
            })),
            message("25", user("3", "Bruno"), "# Manutenção\nHoje às **18h**, com *pausa* de ~~2h~~ __1 hora__. Senha: ||abc 123||\n- salvar os arquivos\n- rodar `backup.exe`\n> aviso da TI\n```\nnet stop spooler\n    net start spooler\n```\nDetalhes [no manual](https://example.com/manual).", json!({
                "attachments": [{ "id": "2", "filename": "tela.png", "size": 152133, "url": "https://example.invalid/t.png",
                    "content_type": "image/png", "width": 1600, "height": 900 },
                    { "id": "3", "filename": "treino.mp4", "size": 852133, "url": "https://example.invalid/v.mp4",
                    "content_type": "video/mp4", "width": 640, "height": 360 }],
            })),
            message("27", user("7", "Fábio"), "", json!({ "type": 7 })),
            message("28", user("7", "Fábio"), "https://example.com/gif", json!({
                "embeds": [{ "type": "gifv", "url": "https://example.com/gif", "thumbnail": { "url": "https://example.invalid/a.webp",
                    "content_type": "image/webp", "width": 160, "height": 90 } }],
            })),
            message("29", user("2", "Ana"), "", json!({ "stickers": [{ "id": "77", "name": "oi", "animated": true }] })),
            message("30", user("1", "Você"), "Obrigado <@2>! <:emote_70:70> Uma linha bem comprida para testar a quebra automática de texto dentro da janela de conversa, com emoji no meio \u{1f389} e no fim \u{2705}", json!({
                "mentions": [user("2", "Ana")],
                "referenced_message": { "id": "10", "author": user("2", "Ana"), "content": "" },
            })),
        ]),
    });
    state.handle(Msg::Image(
        "https://example.invalid/media/avatars/2/demo.png?size=128".into(),
        Some(include_bytes!("../assets/emoji/1f431.png").to_vec()),
    ));
    if std::env::var_os("FLUXER_DEMO_SEM_LOGO").is_none() {
        state.handle(Msg::Image(
            "https://example.invalid/media/icons/50/demo.png?size=128".into(),
            Some(include_bytes!("../assets/emoji/1f431.png").to_vec()),
        ));
    }
    // Test files for the GIF and the sticker, after the downloads fail.
    if let Some(dir) = std::env::var_os("FLUXER_DEMO_MEDIA").map(std::path::PathBuf::from) {
        std::thread::spawn(move || {
            let send = |url: String, file: &str| {
                fltk::app::Sender::get().send(Msg::Image(url, std::fs::read(dir.join(file)).ok()));
            };
            // Repeats to reach what is only requested when the list is opened.
            for _ in 0..8 {
                std::thread::sleep(std::time::Duration::from_millis(500));
                send("https://example.invalid/a.webp?width=160&height=90&format=webp&animated=true".into(), "gif.gif");
                for (i, animated) in (70..95).flat_map(|i| [(i, true), (i, false)]) {
                    send(format!("https://example.invalid/media/stickers/{i}.webp?size=160&animated={animated}"), "figurinha.webp");
                    send(format!("https://example.invalid/media/emojis/{i}.webp?size=48&animated={animated}"), "gif.gif");
                }
            }
        });
    }
    // Mention of one of the user's roles.
    state.dispatch(
        "MESSAGE_CREATE",
        &json!({ "id": "940", "channel_id": "203", "author": user("2", "Ana"), "content": "<@&61> podem ver?",
            "mention_roles": ["61"], "timestamp": "2026-01-10T13:00:00Z" }),
    );
    // Direct message with no window open.
    state.dispatch(
        "MESSAGE_CREATE",
        &json!({ "id": "950", "channel_id": "102", "author": user("5", "Diego"), "content": "Oi, tudo bem?",
            "timestamp": "2026-01-10T13:00:00Z" }),
    );
}
