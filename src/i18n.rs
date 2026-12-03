//! Interface texts in every supported language.
//!
//! Each entry lists the English and the Portuguese text side by side, so a
//! missing translation does not compile. To add a language, add a variant to
//! `Lang`, an entry to `LANGUAGES` and a column to the two tables below.

use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang {
    En,
    Pt,
}

/// Choices for `Config::language`: code and name in the language itself.
/// The empty code follows Windows.
pub const LANGUAGES: [(&str, Lang); 2] = [("en", Lang::En), ("pt", Lang::Pt)];

static CURRENT: AtomicU8 = AtomicU8::new(Lang::En as u8);

pub fn lang() -> Lang {
    if CURRENT.load(Ordering::Relaxed) == Lang::Pt as u8 {
        Lang::Pt
    } else {
        Lang::En
    }
}

/// Language of a `Config::language` value; unknown codes follow Windows.
pub fn resolve(code: &str) -> Lang {
    LANGUAGES.iter().find(|l| l.0 == code).map_or_else(system, |l| l.1)
}

/// Sets the language of the whole program. Windows already built keep their texts.
pub fn init(code: &str) {
    CURRENT.store(resolve(code) as u8, Ordering::Relaxed);
}

pub fn name(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "English",
        Lang::Pt => "Português",
    }
}

fn system() -> Lang {
    const PORTUGUESE: u16 = 0x16;
    // SAFETY: only queries the system.
    let id = unsafe { GetUserDefaultUILanguage() };
    // The low 10 bits are the primary language.
    if id & 0x3ff == PORTUGUESE {
        Lang::Pt
    } else {
        Lang::En
    }
}

/// Notice that a language change needs a restart, written in the new language.
pub fn restart_notice(new: Lang) -> &'static str {
    match new {
        Lang::En => "Restart Fluxer Lite to apply the new language.",
        Lang::Pt => "Reinicie o Fluxer Lite para aplicar o novo idioma.",
    }
}

macro_rules! texts {
    ($($name:ident: $en:literal, $pt:literal;)*) => {$(
        pub fn $name() -> &'static str {
            match lang() {
                Lang::En => $en,
                Lang::Pt => $pt,
            }
        }
    )*};
}

macro_rules! formats {
    ($($name:ident($($arg:ident),+): $en:literal, $pt:literal;)*) => {$(
        pub fn $name($($arg: impl Display),+) -> String {
            match lang() {
                Lang::En => format!($en),
                Lang::Pt => format!($pt),
            }
        }
    )*};
}

texts! {
    // Common
    ok: "OK", "OK";
    cancel: "Cancel", "Cancelar";
    save: "Save", "Salvar";
    send: "Send", "Enviar";
    open: "Open", "Abrir";
    delete: "Delete", "Apagar";
    leave: "Leave", "Sair";
    minimize: "Minimize", "Minimizar";
    maximize: "Maximize or restore", "Maximizar ou restaurar";
    close: "Close", "Fechar";
    file: "file", "arquivo";

    // Sign-in and session
    login_window: "Fluxer Lite - Sign in", "Fluxer Lite - Entrar";
    sign_in: "Sign in", "Entrar";
    server_field: "Server (e.g. chat.company.com)", "Servidor (ex.: chat.empresa.com)";
    user_field: "Username", "Usuário";
    password_field: "Password", "Senha";
    remember: " Stay signed in", " Manter conectado";
    show_password: " Show password", " Mostrar senha";
    code_field: "Authenticator code", "Código do autenticador";
    connecting: "Connecting...", "Conectando...";
    sign_in_again: "Please sign in again.", "Entre novamente.";
    checking_code: "Checking code...", "Verificando código...";
    enter_server: "Enter the server address.", "Informe o endereço do servidor.";
    enter_credentials: "Enter username and password.", "Informe usuário e senha.";
    signing_in: "Signing in... the security check may take a while on old machines.",
        "Entrando... a verificação de segurança pode demorar em máquinas antigas.";
    enter_code: "Enter the code from your authenticator app.",
        "Digite o código do seu aplicativo autenticador.";
    session_expired: "Session expired. Please sign in again.", "Sessão expirada. Entre novamente.";
    sign_out: "Sign out", "Sair da conta";
    confirm_sign_out: "Sign out of this account?", "Sair desta conta?";

    // Status
    online: "Online", "Online";
    away: "Away", "Ausente";
    busy: "Busy", "Ocupado";
    invisible: "Invisible", "Invisível";

    // Main window
    server_tab: "Server", "Servidor";
    members_tab: "Members", "Membros";
    profile_tip: "Change status or sign out", "Alterar estado ou sair da conta";
    new_group: "New group", "Novo grupo";
    theme_tip: "Switch between light and dark theme", "Alternar tema claro ou escuro";
    settings: "Settings", "Configurações";
    search: "Search", "Buscar";
    nothing_found: "Nothing found.", "Nada encontrado.";
    no_channels: "No channels available.", "Nenhum canal disponível.";
    nobody: "Nobody here yet.", "Ninguém por aqui ainda.";
    channels: "Channels", "Canais";
    friend_requests: "Friend requests", "Pedidos de amizade";
    new_messages: "New messages", "Novas mensagens";
    groups: "Groups", "Grupos";
    group: "Group", "Grupo";
    offline: "Offline", "Offline";
    outside_server: "Not in the server", "Fora do servidor";
    open_chat: "Open conversation", "Abrir conversa";
    mark_read: "Mark as read", "Marcar como lida";
    already_friend: "Already your friend", "Já é seu amigo";
    accept_friend: "Accept friend request", "Aceitar pedido de amizade";
    friend_sent: "Friend request sent", "Pedido de amizade enviado";
    add_friend: "Add friend", "Adicionar amigo";
    send_message: "Send message", "Enviar mensagem";
    group_members_picker: "New group - members", "Novo grupo - participantes";
    creating_group: "Creating group...", "Criando grupo...";

    // Tray
    tray_open: "Open Fluxer Lite", "Abrir Fluxer Lite";
    tray_quit: "Quit", "Encerrar";

    // Settings
    dark_theme: "Dark theme", "Tema escuro";
    show_photos: "Show profile pictures", "Mostrar fotos de perfil";
    notifications: "Notifications near the clock", "Notificações perto do relógio";
    sound: "Sound on new messages", "Som ao receber mensagens";
    close_hides: "Closing the window keeps the app running", "Fechar a janela mantém o programa aberto";
    autostart: "Start with Windows", "Iniciar com o Windows";
    on_direct_message: "When a direct message arrives", "Ao receber uma mensagem direta";
    popup_minimized: "Open minimized and flashing", "Abrir minimizada e piscando";
    popup_behind: "Open behind the current window", "Abrir atrás da janela em uso";
    popup_none: "Do not open a window", "Não abrir janela";
    language: "Language", "Idioma";
    language_auto: "Automatic (Windows)", "Automático (Windows)";

    // Conversation
    group_menu_tip: "Group members and options", "Participantes e opções do grupo";
    close_channel: "Close channel", "Fechar canal";
    cancel_reply: "Cancel", "Cancelar";
    attach_tip: "Send files or images (drag and drop and Ctrl+V also work)",
        "Enviar arquivos ou imagens (também aceita arrastar e Ctrl+V)";
    emoji_tip: "Emojis, emotes and stickers", "Emojis, emotes e figurinhas";
    send_tip: "Enter sends; Shift+Enter adds a line break", "Enter envia; Shift+Enter quebra a linha";
    loading: "Loading...", "Carregando...";
    load_older: "Load earlier messages", "Carregar mensagens anteriores";
    no_messages: "No messages yet.", "Nenhuma mensagem ainda.";
    image_unavailable: "image unavailable", "imagem indisponível";
    image_loading: "loading image...", "carregando imagem...";
    stickers: "Stickers", "Figurinhas";
    no_emotes: "This server has no emotes.", "O servidor não tem emotes.";
    no_stickers: "This server has no stickers.", "O servidor não tem figurinhas.";
    sticker_tag: "[sticker]", "[figurinha]";
    attachment_tag: "[attachment]", "[anexo]";
    has_media: "Message contains attached media", "A mensagem contém mídia anexada";
    original_not_found: "The original message was not found.", "A mensagem original não foi encontrada.";
    edited: ", edited", ", editada";
    someone: "someone", "alguém";
    left_group: "left the group", "saiu do grupo";
    started_call: "started a call", "iniciou uma chamada";
    renamed_group: "changed the group name", "mudou o nome do grupo";
    changed_icon: "changed the group icon", "mudou o ícone do grupo";
    pinned: "pinned a message", "fixou uma mensagem";
    joined: "joined the server", "entrou no servidor";
    role: "role", "cargo";
    channel: "channel", "canal";
    several_typing: "Several people are typing...", "Várias pessoas estão digitando...";
    send_files_title: "Send files", "Enviar arquivos";
    confirm_paste: "Send the copied image?", "Enviar a imagem copiada?";
    too_many_files: "Send at most 10 files at a time.", "Envie no máximo 10 arquivos por vez.";
    upload_busy: "Wait for the current upload to finish.", "Aguarde o envio atual terminar.";
    preparing_upload: "Preparing upload...", "Preparando envio...";
    save_file_title: "Save file", "Salvar arquivo";
    reply: "Reply", "Responder";
    react: "React...", "Reagir...";
    months: "January February March April May June July August September October November December",
        "janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro";
    copy_text: "Copy text", "Copiar texto";
    copy_link: "Copy message link", "Copiar link da mensagem";
    copy_id: "Copy message ID", "Copiar ID da mensagem";
    edit: "Edit", "Editar";
    pin: "Pin", "Fixar";
    unpin: "Unpin", "Desafixar";
    mark_unread: "Mark as unread", "Marcar como não lida";
    editing_message: "Editing message - Enter saves, Esc cancels", "Editando mensagem - Enter salva, Esc cancela";
    confirm_delete: "Delete this message?", "Apagar esta mensagem?";
    view_members: "View members", "Ver participantes";
    add_people: "Add people...", "Adicionar pessoas...";
    rename_group: "Rename group...", "Renomear grupo...";
    leave_group: "Leave group", "Sair do grupo";
    add_to_group: "Add to group", "Adicionar ao grupo";
    group_name: "Group name:", "Nome do grupo:";
    confirm_leave_group: "Leave this group?", "Sair deste grupo?";

    // Images and videos
    downloading_video: "Downloading video...", "Baixando vídeo...";
    video_failed: "Windows could not play this video. Use Save to open it in another program.",
        "O Windows não conseguiu reproduzir este vídeo. Use Salvar para abrir em outro programa.";
    loading_image: "Loading image...", "Carregando imagem...";
    image_failed: "Could not show the image. Use Save to open it in another program.",
        "Não foi possível mostrar a imagem. Use Salvar para abrir em outro programa.";

    // Network errors
    needs_https: "the server must use https://", "o servidor precisa usar https://";
    not_fluxer: "this does not look like a Fluxer server", "não parece um servidor Fluxer";
    no_gateway: "server without a gateway address", "servidor sem endereço de gateway";
    insecure_server: "the server announced an address without TLS",
        "o servidor anunciou um endereço sem TLS";
    passkey_only: "this account only accepts a passkey; enable an authenticator app",
        "esta conta só aceita chave de acesso; ative um app autenticador";
    bad_login_reply: "unexpected sign-in response", "resposta de login inesperada";
    code_refused: "code refused", "código recusado";
    upload_denied: "the server did not allow the upload", "o servidor não liberou o envio";
    bad_upload_plan: "invalid upload plan", "plano de envio inválido";
    insecure_upload: "upload address without TLS", "endereço de envio sem TLS";
    insecure_file: "file address without TLS", "endereço de arquivo sem TLS";
    captcha_invalid: "captcha: invalid challenge", "captcha: desafio inválido";
    captcha_timeout: "captcha: timed out", "captcha: tempo esgotado";
    invalid_address: "invalid address", "endereço inválido";
    address_not_found: "address not found", "endereço não encontrado";
    no_reply: "no response from the server", "sem resposta do servidor";
    server_silent: "the server did not respond", "o servidor não respondeu";
    reconnect_requested: "the server asked to reconnect", "o servidor pediu reconexão";
    gateway_expired: "session expired", "sessão expirada";
    unknown_format: "unknown format", "formato desconhecido";
}

formats! {
    retry_later(error): "{error}\nRetrying in 15 seconds.", "{error}\nNova tentativa em 15 segundos.";
    video_progress(percent): "Downloading video: {percent}%", "Baixando vídeo: {percent}%";
    send_failed(error): "Could not send:\n{error}", "Não foi possível enviar:\n{error}";
    reconnecting(why): "Reconnecting... {why}", "Reconectando... {why}";
    trying_to_connect(why): "Trying to connect... {why}", "Tentando conectar... {why}";
    tray_one(title): "{title} - 1 new message", "{title} - 1 mensagem nova";
    tray_many(title, count): "{title} - {count} new messages", "{title} - {count} mensagens novas";
    chat_window(title): "{title} - Conversation", "{title} - Conversa";
    replying_to(who): "Replying to {who}", "Respondendo a {who}";
    long_date(day, month, year): "{month} {day}, {year}", "{day} de {month} de {year}";
    added_to_group(name): "added {name} to the group", "adicionou {name} ao grupo";
    removed_from_group(name): "removed {name} from the group", "removeu {name} do grupo";
    renamed_group_to(name): "changed the group name to {name}", "mudou o nome do grupo para {name}";
    follows_news(name): "started publishing announcements from {name} here",
        "passou a publicar aqui os anúncios de {name}";
    created_thread(name): "created the thread {name}", "criou o tópico {name}";
    sender_in(sender, place): "{sender} in {place}", "{sender} em {place}";
    load_failed(error): "Could not load the messages:\n{error}",
        "Não foi possível carregar as mensagens:\n{error}";
    one_typing(name): "{name} is typing...", "{name} está digitando...";
    some_typing(names): "{names} are typing...", "{names} estão digitando...";
    confirm_send_files(count, title): "Send {count} file(s) to {title}?",
        "Enviar {count} arquivo(s) para {title}?";
    paste_failed(error): "Could not prepare the image: {error}",
        "Não foi possível preparar a imagem: {error}";
    message_too_long(limit): "The message exceeds the limit of {limit} characters.",
        "A mensagem passa do limite de {limit} caracteres.";
    upload_progress(index, total, percent): "Uploading file {index} of {total}: {percent}%",
        "Enviando arquivo {index} de {total}: {percent}%";
    download_progress(name, percent): "Downloading {name}: {percent}%", "Baixando {name}: {percent}%";
    confirm_link(url): "Open this link in the browser?\n{url}", "Abrir este link no navegador?\n{url}";
    you(name): "{name} (you)", "{name} (você)";
    http_error(status): "HTTP error {status}", "erro HTTP {status}";
    server_unavailable(error): "server unavailable: {error}", "servidor indisponível: {error}";
    network_failure(error): "network failure: {error}", "falha de rede: {error}";
    file_too_big(name): "{name}: larger than the server limit", "{name}: maior que o limite do servidor";
    upload_refused(status): "upload refused (HTTP {status})", "envio recusado (HTTP {status})";
    upload_failed(error): "upload failed: {error}", "falha no envio: {error}";
    download_failed(error): "download failed: {error}", "falha ao baixar: {error}";
    captcha_algorithm(algorithm): "captcha: unsupported algorithm ({algorithm})",
        "captcha: algoritmo não suportado ({algorithm})";
    connection_closed(code, reason): "connection closed ({code}) {reason}",
        "conexão encerrada ({code}) {reason}";
}
