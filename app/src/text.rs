//! Everything Clipper says, in every language it speaks. A text that lacks one of them does not
//! compile. The columns go as `Lang` does: English, Russian, Spanish, Portuguese of Brazil, German.
use std::fmt::Display;

use crate::lang::{self, Lang};

macro_rules! texts {
    (@one $name:ident [] $en:literal $ru:literal $es:literal $pt:literal $de:literal) => {
        pub fn $name() -> &'static str {
            [$en, $ru, $es, $pt, $de][lang::current() as usize]
        }
    };
    (@one $name:ident [$($arg:ident),+] $en:literal $ru:literal $es:literal $pt:literal $de:literal) => {
        pub fn $name($($arg: impl Display),+) -> String {
            match lang::current() {
                Lang::En => format!($en),
                Lang::Ru => format!($ru),
                Lang::Es => format!($es),
                Lang::Pt => format!($pt),
                Lang::De => format!($de),
            }
        }
    };
    ($($name:ident $(($($arg:ident),+))?: $en:literal, $ru:literal, $es:literal, $pt:literal, $de:literal;)+) => {
        $(texts!(@one $name [$($($arg),+)?] $en $ru $es $pt $de);)+
    };
}

// Shared.
texts! {
    save: "Save", "Сохранить", "Guardar", "Salvar", "Speichern";
    cancel: "Cancel", "Отмена", "Cancelar", "Cancelar", "Abbrechen";
    close: "Close", "Закрыть", "Cerrar", "Fechar", "Schließen";
    clear: "Clear", "Очистить", "Borrar", "Limpar", "Leeren";
    open: "Open", "Открыть", "Abrir", "Abrir", "Öffnen";
    folder: "Folder", "Папка", "Carpeta", "Pasta", "Ordner";
    show_in_folder: "Show in folder", "Показать в папке", "Mostrar en la carpeta", "Mostrar na pasta", "Im Ordner anzeigen";
    to_bin: "Move to Recycle Bin", "В корзину", "Mover a la papelera", "Mover para a Lixeira", "In den Papierkorb";
    not_recycled(path): "Could not move {path} to the Recycle Bin", "Не удалось убрать в корзину {path}", "No se pudo mover {path} a la papelera", "Não foi possível mover {path} para a Lixeira", "{path} lässt sich nicht in den Papierkorb verschieben";
    maybe_open: "The file may be open", "Возможно, файл открыт", "Puede que el archivo esté abierto", "O arquivo pode estar aberto", "Vielleicht ist die Datei geöffnet";
    tags: "Tags", "Теги", "Etiquetas", "Tags", "Tags";
    minimize: "Minimize", "Свернуть", "Minimizar", "Minimizar", "Minimieren";
    maximize: "Maximize", "Развернуть", "Maximizar", "Maximizar", "Maximieren";
    restore: "Restore", "Восстановить", "Restaurar", "Restaurar", "Wiederherstellen";
    cut: "Cut", "Вырезать", "Cortar", "Recortar", "Ausschneiden";
    copy: "Copy", "Копировать", "Copiar", "Copiar", "Kopieren";
    paste: "Paste", "Вставить", "Pegar", "Colar", "Einfügen";
    select_all: "Select all", "Выделить всё", "Seleccionar todo", "Selecionar tudo", "Alles auswählen";
    mb(n): "{n:.0} MB", "{n:.0} МБ", "{n:.0} MB", "{n:.0} MB", "{n:.0} MB";
    mb_fine(n): "{n:.1} MB", "{n:.1} МБ", "{n:.1} MB", "{n:.1} MB", "{n:.1} MB";
    gb(n): "{n:.1} GB", "{n:.1} ГБ", "{n:.1} GB", "{n:.1} GB", "{n:.1} GB";
}

// The tray and saving.
texts! {
    save_clip: "Save a clip", "Сохранить клип", "Guardar clip", "Salvar clipe", "Clip speichern";
    open_clipper: "Open Clipper", "Открыть Clipper", "Abrir Clipper", "Abrir o Clipper", "Clipper öffnen";
    quit: "Quit", "Выйти", "Salir", "Sair", "Beenden";
    window_clip: "Clipper: clip", "Clipper: клип", "Clipper: clip", "Clipper: clipe", "Clipper: Clip";
    window_saved: "Clipper: saved", "Clipper: сохранено", "Clipper: guardado", "Clipper: salvo", "Clipper: gespeichert";
    closing: "Closing once the clip is saved", "Закроюсь, когда клип сохранится", "Se cerrará cuando se guarde el clip", "Vai fechar quando o clipe for salvo", "Schließt, sobald der Clip gespeichert ist";
    no_hotkeys: "hotkeys are not available", "горячие клавиши недоступны", "los atajos no están disponibles", "os atalhos não estão disponíveis", "Tastenkürzel sind nicht verfügbar";
    no_hotkey(text): "“{text}” is not a key combination, an example: alt-f8", "«{text}» не похоже на сочетание, пример: alt-f8", "«{text}» no es una combinación de teclas, ejemplo: alt-f8", "“{text}” não é uma combinação de teclas, exemplo: alt-f8", "„{text}“ ist keine Tastenkombination, Beispiel: alt-f8";
    hotkey_taken(text, e): "{text} does not work, another program may be using it ({e})", "{text} не работает, возможно, занята другой программой ({e})", "{text} no funciona, puede que la use otro programa ({e})", "{text} não funciona, outro programa pode estar usando ({e})", "{text} funktioniert nicht, vielleicht nutzt es ein anderes Programm ({e})";
    saving: "Saving", "Сохраняю", "Guardando", "Salvando", "Speichere";
    saved(time, mb): "Saved · {time} · {mb:.1} MB", "Сохранено · {time} · {mb:.1} МБ", "Guardado · {time} · {mb:.1} MB", "Salvo · {time} · {mb:.1} MB", "Gespeichert · {time} · {mb:.1} MB";
    saved_full(folder, time): "No room in the clip folder, saved to {folder} · {time}", "В папке клипов нет места, сохранено в {folder} · {time}", "No hay espacio en la carpeta de clips, guardado en {folder} · {time}", "Sem espaço na pasta dos clipes, salvo em {folder} · {time}", "Kein Platz im Clip-Ordner, gespeichert in {folder} · {time}";
    saved_elsewhere(folder, time): "The clip folder cannot be written, saved to {folder} · {time}", "В папку клипов не записать, сохранено в {folder} · {time}", "No se puede escribir en la carpeta de clips, guardado en {folder} · {time}", "Não dá para gravar na pasta dos clipes, salvo em {folder} · {time}", "Clip-Ordner nicht beschreibbar, gespeichert in {folder} · {time}";
    not_saved(e): "Clip not saved: {e}", "Клип не сохранён: {e}", "Clip no guardado: {e}", "Clipe não salvo: {e}", "Clip nicht gespeichert: {e}";
    not_listed(e): "The clip is saved but did not get into the list: {e}", "Клип сохранён, но не попал в список: {e}", "El clip se guardó, pero no entró en la lista: {e}", "O clipe foi salvo, mas não entrou na lista: {e}", "Der Clip ist gespeichert, fehlt aber in der Liste: {e}";
    not_running: "the recorder is not running", "рекордер не запущен", "el grabador no está en marcha", "o gravador não está em execução", "der Rekorder läuft nicht";
    restarted: "the recorder restarted", "рекордер перезапустился", "el grabador se reinició", "o gravador reiniciou", "der Rekorder wurde neu gestartet";
    other_recorder(e): "the recorder is of another version: {e}", "рекордер другой версии: {e}", "el grabador es de otra versión: {e}", "o gravador é de outra versão: {e}", "der Rekorder hat eine andere Version: {e}";
    recorder_not_started(e): "the recorder did not start: {e}", "рекордер не запустился: {e}", "el grabador no arrancó: {e}", "o gravador não iniciou: {e}", "der Rekorder ist nicht gestartet: {e}";
    test_good(secs, kb): "the test clip is fine: {secs:.1} s, video and 4 audio tracks, {kb} KB", "тестовый клип в порядке: {secs:.1} с, видео и 4 звуковые дорожки, {kb} КБ", "el clip de prueba está bien: {secs:.1} s, vídeo y 4 pistas de audio, {kb} KB", "o clipe de teste está certo: {secs:.1} s, vídeo e 4 faixas de áudio, {kb} KB", "der Testclip ist in Ordnung: {secs:.1} s, Video und 4 Tonspuren, {kb} KB";
    test_part(secs, video, audio): "the clip is incomplete: {secs:.1} s, video: {video}, audio: {audio}. Wait a few seconds after the start and try again", "клип неполный: {secs:.1} с, видео: {video}, звук: {audio}. Подождите пару секунд после запуска и повторите", "el clip está incompleto: {secs:.1} s, vídeo: {video}, audio: {audio}. Espera unos segundos tras el arranque e inténtalo de nuevo", "o clipe está incompleto: {secs:.1} s, vídeo: {video}, áudio: {audio}. Espere alguns segundos após o início e tente de novo", "der Clip ist unvollständig: {secs:.1} s, Video: {video}, Ton: {audio}. Warte nach dem Start ein paar Sekunden und versuche es erneut";
    test_unread: "the file of the clip cannot be read", "файл клипа не читается", "no se puede leer el archivo del clip", "não foi possível ler o arquivo do clipe", "die Clipdatei ist nicht lesbar";
    config_not_saved(e): "settings not saved: {e}", "настройки не сохранены: {e}", "ajustes no guardados: {e}", "configurações não salvas: {e}", "Einstellungen nicht gespeichert: {e}";
    autostart_not_set(code): "starting with Windows not changed (code {code})", "автозапуск не изменён (код {code})", "el inicio con Windows no cambió (código {code})", "o início com o Windows não mudou (código {code})", "Autostart nicht geändert (Code {code})";
}

// The save window.
texts! {
    clip_name: "Name of the clip", "Название клипа", "Nombre del clip", "Nome do clipe", "Name des Clips";
    save_enter: "Save (Enter)", "Сохранить (Enter)", "Guardar (Enter)", "Salvar (Enter)", "Speichern (Enter)";
    cancel_esc: "Cancel (Esc)", "Отмена (Esc)", "Cancelar (Esc)", "Cancelar (Esc)", "Abbrechen (Esc)";
    clip_start: "Start of the clip", "Начало клипа", "Inicio del clip", "Início do clipe", "Anfang des Clips";
    clip_first_frame: "First frame of the clip", "Первый кадр клипа", "Primer fotograma del clip", "Primeiro quadro do clipe", "Erstes Bild des Clips";
    see_doctor: "The recorder is not running. Doctor will tell why", "Рекордер не запущен. Причину покажет Doctor", "El grabador no está en marcha. Doctor dirá por qué", "O gravador não está em execução. O Doctor dirá por quê", "Der Rekorder läuft nicht. Doctor zeigt den Grund";
    all_there_is(asked): "of {asked}, the buffer has no more", "из {asked}, больше нет в буфере", "de {asked}, no hay más en el búfer", "de {asked}, não há mais no buffer", "von {asked}, mehr ist nicht im Puffer";
    in_buffer: "What is in the buffer", "Что в буфере", "Contenido del búfer", "O que há no buffer", "Inhalt des Puffers";
}

// The main window.
texts! {
    page: "Section", "Раздел", "Sección", "Seção", "Bereich";
    clips: "Clips", "Клипы", "Clips", "Clipes", "Clips";
    stats: "Statistics", "Статистика", "Estadísticas", "Estatísticas", "Statistik";
    settings: "Settings", "Настройки", "Ajustes", "Ajustes", "Optionen";
    not_admin: "Running as administrator was cancelled", "Запуск с правами администратора отменён", "Se canceló la ejecución como administrador", "A execução como administrador foi cancelada", "Der Start als Administrator wurde abgebrochen";
    starting: "Starting", "Запускаюсь", "Arrancando", "Iniciando", "Startet";
    all_works: "Everything works", "Всё работает", "Todo funciona", "Tudo funciona", "Alles läuft";
    works_but: "Works, with remarks", "Работает, но есть замечания", "Funciona, con avisos", "Funciona, com avisos", "Läuft, mit Hinweisen";
    must_mend: "Needs fixing", "Нужно починить", "Hay que arreglarlo", "Precisa de conserto", "Muss behoben werden";
    recording_now(name): "Recording {name}", "Сейчас пишется {name}", "Grabando {name}", "Gravando {name}", "Aufgenommen wird {name}";
    check_all: "Check everything", "Проверить всё", "Comprobar todo", "Verificar tudo", "Alles prüfen";
    time_ago(time): "{time} ago", "{time} назад", "hace {time}", "há {time}", "vor {time}";
    now: "now", "сейчас", "ahora", "agora", "jetzt";
    attention: "Needs attention", "Требует внимания", "Requiere atención", "Requer atenção", "Braucht Aufmerksamkeit";
    in_order: "In order", "В порядке", "En orden", "Em ordem", "In Ordnung";
    copy_report: "Copy the report", "Скопировать отчёт", "Copiar el informe", "Copiar o relatório", "Bericht kopieren";
    report_copied: "Report copied", "Отчёт скопирован", "Informe copiado", "Relatório copiado", "Bericht kopiert";
    encoder_failed(e): "an encoder did not start: {e}", "кодировщик не запустился: {e}", "un codificador no arrancó: {e}", "um codificador não iniciou: {e}", "ein Encoder ist nicht gestartet: {e}";
}

// The Doctor.
texts! {
    this_is_a_game: "This is a game", "Это игра", "Es un juego", "É um jogo", "Das ist ein Spiel";
    not_a_game: "Not a game", "Это не игра", "No es un juego", "Não é um jogo", "Kein Spiel";
    another_way: "Another way", "Другой способ", "Otro método", "Outro método", "Andere Methode";
    restart: "Restart", "Перезапустить", "Reiniciar", "Reiniciar", "Neu starten";
    run_as_admin: "Run as administrator", "Запустить с правами", "Ejecutar como admin", "Executar como admin", "Als Admin starten";
    set_up: "Set up", "Настроить", "Configurar", "Configurar", "Einrichten";
    shrink_buffer: "Shrink the buffer", "Уменьшить буфер", "Reducir el búfer", "Reduzir o buffer", "Puffer verkleinern";
    turn_on: "Turn on", "Включить", "Activar", "Ativar", "Einschalten";
    game_capture: "game capture", "захват игры", "captura del juego", "captura do jogo", "Spielaufnahme";
    window_capture: "window capture", "захват окна", "captura de la ventana", "captura da janela", "Fensteraufnahme";
    screen_capture: "screen capture", "захват экрана", "captura de la pantalla", "captura da tela", "Bildschirmaufnahme";
    automatic: "automatic", "авто", "automático", "automático", "automatisch";
    recorder: "Recorder", "Рекордер", "Grabador", "Gravador", "Rekorder";
    game: "Game", "Игра", "Juego", "Jogo", "Spiel";
    picture: "Picture", "Картинка", "Imagen", "Imagem", "Bild";
    rights: "Rights", "Права", "Permisos", "Permissões", "Rechte";
    encoder: "Encoder", "Кодировщик", "Codificador", "Codificador", "Encoder";
    smoothness: "Smoothness", "Плавность", "Fluidez", "Fluidez", "Flüssigkeit";
    buffer: "Buffer", "Буфер", "Búfer", "Buffer", "Puffer";
    memory: "Memory", "Память", "Memoria", "Memória", "Speicher";
    all_sound: "All sound", "Общий звук", "Todo el sonido", "Todo o som", "Gesamtton";
    game_sound: "Game sound", "Звук игры", "Sonido del juego", "Som do jogo", "Spielton";
    microphone: "Microphone", "Микрофон", "Micrófono", "Microfone", "Mikrofon";
    hotkey: "Hotkey", "Горячая клавиша", "Atajo", "Atalho", "Tastenkürzel";
    clip_folder: "Clip folder", "Папка клипов", "Carpeta de clips", "Pasta dos clipes", "Clip-Ordner";
    autostart: "Autostart", "Автозапуск", "Inicio automático", "Início automático", "Autostart";
    starts: "starting…", "запускается…", "arrancando…", "iniciando…", "startet…";
    recording_stopped: "recording has stopped", "запись остановилась", "la grabación se detuvo", "a gravação parou", "die Aufnahme wurde angehalten";
    works_restarted(n): "works, restarts so far: {n}", "работает, перезапусков: {n}", "funciona, reinicios: {n}", "funciona, reinícios: {n}", "läuft, Neustarts bisher: {n}";
    works: "works", "работает", "funciona", "funciona", "läuft";
    no_game(exe): "none. Last window: {exe}", "нет. Последнее окно: {exe}", "ninguno. Última ventana: {exe}", "nenhum. Última janela: {exe}", "keins. Letztes Fenster: {exe}";
    no_game_screen: "none, recording the screen", "нет, пишется экран", "ninguno, se graba la pantalla", "nenhum, gravando a tela", "keins, der Bildschirm wird aufgenommen";
    paused_locked: "paused: the computer is locked", "пауза: компьютер заблокирован", "en pausa: el equipo está bloqueado", "em pausa: o computador está bloqueado", "Pause: der Computer ist gesperrt";
    game_hidden: "the game is minimized, the desktop stays out of the clip", "игра свёрнута, рабочий стол в клип не попадает", "el juego está minimizado, el escritorio no entra en el clip", "o jogo está minimizado, a área de trabalho não entra no clipe", "das Spiel ist minimiert, der Desktop kommt nicht in den Clip";
    black(method): "{method}: the picture is black", "{method}: кадр чёрный", "{method}: la imagen está negra", "{method}: a imagem está preta", "{method}: das Bild ist schwarz";
    game_away: "the game is not in focus, recording the screen", "игра не в фокусе, пишется экран", "el juego no está en primer plano, se graba la pantalla", "o jogo não está em foco, gravando a tela", "das Spiel ist nicht im Vordergrund, der Bildschirm wird aufgenommen";
    hooking(method): "connecting to the game, {method} meanwhile", "подключаюсь к игре, пока {method}", "conectando con el juego, mientras tanto {method}", "conectando ao jogo, por enquanto {method}", "verbinde mit dem Spiel, solange {method}";
    not_hooked(method): "the game did not let itself be captured, using {method}", "игра не дала себя захватить, работает {method}", "el juego no se dejó capturar, se usa {method}", "o jogo não permitiu a captura, usando {method}", "das Spiel ließ sich nicht aufnehmen, es läuft {method}";
    picture_good(method): "{method}, the picture is live", "{method}, картинка живая", "{method}, la imagen llega bien", "{method}, a imagem está ativa", "{method}, das Bild ist da";
    game_is_admin(name): "{name} runs as administrator, capture and the hotkey may not work", "{name} запущена от администратора, захват и горячая клавиша могут не работать", "{name} se ejecuta como administrador, la captura y el atajo pueden fallar", "{name} está rodando como administrador, a captura e o atalho podem falhar", "{name} läuft als Administrator, Aufnahme und Tastenkürzel können ausfallen";
    processor: "processor", "процессор", "procesador", "processador", "Prozessor";
    lagging(lost): "the video card cannot keep up: {lost:.1}% of frames skipped", "видеокарта не успевает: пропущено {lost:.1}% кадров", "la tarjeta gráfica no da abasto: {lost:.1}% de fotogramas perdidos", "a placa de vídeo não dá conta: {lost:.1}% dos quadros perdidos", "die Grafikkarte kommt nicht mit: {lost:.1}% der Bilder verloren";
    buffer_state(have, most, mb, mbits): "{have} of {most} · {mb} MB · {mbits:.1} Mbit/s", "{have} из {most} · {mb} МБ · {mbits:.1} Мбит/с", "{have} de {most} · {mb} MB · {mbits:.1} Mbit/s", "{have} de {most} · {mb} MB · {mbits:.1} Mbit/s", "{have} von {most} · {mb} MB · {mbits:.1} Mbit/s";
    recorder_takes(mb): "the recorder takes {mb} MB", "рекордер занимает {mb} МБ", "el grabador ocupa {mb} MB", "o gravador ocupa {mb} MB", "der Rekorder belegt {mb} MB";
    heard(db): "heard ({db:.0} dB)", "есть ({db:.0} дБ)", "se oye ({db:.0} dB)", "ouvido ({db:.0} dB)", "zu hören ({db:.0} dB)";
    quiet: "quiet", "тихо", "bajo", "baixo", "leise";
    silence: "silence", "тишина", "silencio", "silêncio", "still";
    folder_gone(folder): "{folder} is out of reach", "{folder} недоступна", "{folder} no está disponible", "{folder} não está acessível", "{folder} ist nicht erreichbar";
    folder_left(folder, gb): "{folder} · {gb:.1} GB left", "{folder} · осталось {gb:.1} ГБ", "{folder} · quedan {gb:.1} GB", "{folder} · restam {gb:.1} GB", "{folder} · noch {gb:.1} GB";
    folder_free(folder, gb): "{folder} · {gb:.0} GB free", "{folder} · свободно {gb:.0} ГБ", "{folder} · {gb:.0} GB libres", "{folder} · {gb:.0} GB livres", "{folder} · {gb:.0} GB frei";
    autostart_on: "on", "включён", "activado", "ativado", "an";
    autostart_off: "off, recording will not begin after a reboot", "выключен, после перезагрузки запись не начнётся", "desactivado, tras reiniciar no se grabará", "desativado, após reiniciar não haverá gravação", "aus, nach einem Neustart wird nicht aufgenommen";
    why_marked: "marked by hand", "отмечено вручную", "marcado a mano", "marcado à mão", "von Hand markiert";
    why_store(store): "{store} library", "библиотека {store}", "biblioteca de {store}", "biblioteca {store}", "{store}-Bibliothek";
    why_title: "window title", "заголовок окна", "título de la ventana", "título da janela", "Fenstertitel";
    why_folder: "folder of games", "папка с играми", "carpeta de juegos", "pasta de jogos", "Spieleordner";
    why_guess: "full-screen window", "полноэкранное окно", "ventana a pantalla completa", "janela em tela cheia", "Vollbildfenster";
}

// What the recorder reports. It sends English, and `told` finds it here.
texts! {
    mark_gone: "the recording of this moment is already dropped", "запись этого момента уже отброшена", "la grabación de este momento ya se descartó", "a gravação deste momento já foi descartada", "die Aufnahme dieses Moments ist schon verworfen";
    buffer_empty: "the buffer is empty", "буфер пуст", "el búfer está vacío", "o buffer está vazio", "der Puffer ist leer";
    no_room: "there is no room on the disk", "на диске нет места", "no hay espacio en el disco", "não há espaço no disco", "auf der Festplatte ist kein Platz";
    no_header: "the encoder gave no header", "кодировщик не дал заголовок", "el codificador no dio la cabecera", "o codificador não forneceu o cabeçalho", "der Encoder lieferte keinen Header";
    wrong_place: "the recorder is in a wrong folder", "неверное расположение рекордера", "el grabador está en una carpeta incorrecta", "o gravador está na pasta errada", "der Rekorder liegt im falschen Ordner";
    no_libobs: "libobs did not start", "libobs не запустился", "libobs no arrancó", "libobs não iniciou", "libobs ist nicht gestartet";
    no_video: "video did not start", "видео не запустилось", "el vídeo no arrancó", "o vídeo não iniciou", "Video ist nicht gestartet";
    no_audio: "audio did not start", "звук не запустился", "el audio no arrancó", "o áudio não iniciou", "Ton ist nicht gestartet";
    no_screen: "there is no screen capture", "нет захвата экрана", "no hay captura de pantalla", "não há captura de tela", "keine Bildschirmaufnahme vorhanden";
    no_encoder: "no encoder started", "ни один кодировщик не запустился", "no arrancó ningún codificador", "nenhum codificador iniciou", "kein Encoder ist gestartet";
    encoder_stopped: "the encoder stopped", "кодировщик остановился", "el codificador se detuvo", "o codificador parou", "der Encoder wurde angehalten";
    writing_broke: "writing was interrupted", "запись прервана", "la escritura se interrumpió", "a escrita foi interrompida", "das Schreiben wurde unterbrochen";
    too_long: "the clip is too long for this size", "клип слишком длинный для такого размера, обрежьте его", "el clip es demasiado largo para este tamaño, recórtalo", "o clipe é longo demais para este tamanho, corte-o", "der Clip ist zu lang für diese Größe, kürze ihn";
    clip_unread: "the clip cannot be read", "клип не читается", "no se puede leer el clip", "não foi possível ler o clipe", "der Clip ist nicht lesbar";
    copy_unwritten: "the copy cannot be written", "копия не записывается", "no se puede escribir la copia", "não foi possível gravar a cópia", "die Kopie lässt sich nicht schreiben";
    no_h264: "H.264 cannot be encoded", "не удаётся кодировать H.264", "no se puede codificar en H.264", "não foi possível codificar em H.264", "H.264 lässt sich nicht kodieren";
    muxer_failed: "the muxer ended with an error", "muxer завершился с ошибкой", "el muxer terminó con un error", "o muxer terminou com erro", "der Muxer endete mit einem Fehler";
}

/// An error of the recorder, which may have details after a colon. One not known stays as it is.
pub fn told(error: &str) -> String {
    let (what, detail) = error.split_once(": ").map_or((error, None), |(w, d)| (w, Some(d)));
    let what = match what {
        "the recording of this moment is already dropped" => mark_gone(),
        "the buffer is empty" => buffer_empty(),
        "there is no room on the disk" => no_room(),
        "the encoder gave no header" => no_header(),
        "the recorder is in a wrong folder" => wrong_place(),
        "libobs did not start" => no_libobs(),
        "video did not start" => no_video(),
        "audio did not start" => no_audio(),
        "there is no screen capture" => no_screen(),
        "no encoder started" => no_encoder(),
        "the encoder stopped" => encoder_stopped(),
        "writing was interrupted" => writing_broke(),
        "the muxer ended with an error" => muxer_failed(),
        "the clip is too long for this size" => too_long(),
        "the clip cannot be read" => clip_unread(),
        "the copy cannot be written" => copy_unwritten(),
        "H.264 cannot be encoded" => no_h264(),
        _ => return error.to_owned(),
    };
    detail.map_or_else(|| what.to_owned(), |d| format!("{what}: {d}"))
}

// The settings.
texts! {
    clip: "Clip", "Клип", "Clip", "Clipe", "Clip";
    quick_hotkey: "Save at once", "Сохранить сразу", "Guardar al instante", "Salvar na hora", "Sofort speichern";
    quick_hotkey_about: "The whole buffer, without the window. The clip gets the tag #inbox", "Весь буфер, без окна. Клип получит тег #inbox", "Todo el búfer, sin ventana. El clip recibe la etiqueta #inbox", "O buffer inteiro, sem janela. O clipe recebe a tag #inbox", "Der ganze Puffer, ohne Fenster. Der Clip bekommt den Tag #inbox";
    hotkey_off: "Off", "Выключено", "Desactivado", "Desativado", "Aus";
    hotkey_about: "Click it to change it", "Нажмите на неё, чтобы сменить", "Haz clic para cambiarlo", "Clique para mudar", "Zum Ändern anklicken";
    film: "Frames on the bar", "Кадры на полосе", "Fotogramas en la barra", "Quadros na barra", "Bilder auf der Leiste";
    film_about: "And trimming with the mouse. A plain bar without them", "И обрезка мышью. Без них обычная полоса", "Y recorte con el ratón. Sin ellos, una barra simple", "E corte com o mouse. Sem eles, uma barra simples", "Und Kürzen mit der Maus. Ohne sie eine einfache Leiste";
    stock: "Film", "Плёнка", "Película", "Filme", "Film";
    stock_grey: "Black and white", "Чёрно-белая", "Blanco y negro", "Preto e branco", "Schwarz-weiß";
    stock_grey_about: "For pictures of clips. The clips stay as they are", "Для кадров клипов. Сами клипы не меняются", "Para las imágenes de los clips. Los clips no cambian", "Para as imagens dos clipes. Os clipes não mudam", "Für Bilder der Clips. Die Clips selbst bleiben, wie sie sind";
    stock_color: "Colour", "Цветная", "En color", "Em cores", "Farbe";
    stock_color_about: "Pictures of clips as they were recorded", "Кадры клипов такие, как записаны", "Las imágenes de los clips, tal como se grabaron", "As imagens dos clipes como foram gravadas", "Bilder der Clips, wie sie aufgenommen wurden";
    stock_contrast: "Contrast", "Контраст", "Contraste", "Contraste", "Kontrast";
    stock_contrast_about: "Black and white with deep shadows", "Чёрно-белая с глубокими тенями", "Blanco y negro con sombras profundas", "Preto e branco com sombras profundas", "Schwarz-weiß mit tiefen Schatten";
    stock_sepia: "Sepia", "Сепия", "Sepia", "Sépia", "Sepia";
    stock_sepia_about: "Brown, like an old print", "Коричневая, как старый отпечаток", "Marrón, como una copia antigua", "Marrom, como uma cópia antiga", "Braun wie ein alter Abzug";
    stock_silver: "Silver", "Серебро", "Plata", "Prata", "Silber";
    stock_silver_about: "Cold and bluish, like night in silent films", "Холодная, с синевой, как ночь в немом кино", "Fría y azulada, como la noche en el cine mudo", "Fria e azulada, como a noite no cinema mudo", "Kühl und bläulich, wie die Nacht im Stummfilm";
    stock_two: "Two colours", "Двухцветная", "Dos colores", "Duas cores", "Zwei Farben";
    stock_two_about: "Red and green, like colour films of the 1920s", "Красный и зелёный, как в цветном кино 1920-х", "Rojo y verde, como el cine en color de los años 20", "Vermelho e verde, como o cinema em cores dos anos 1920", "Rot und Grün, wie im Farbfilm der 1920er";
    boring: "Boring mode", "Скучный режим", "Modo aburrido", "Modo sem graça", "Langweiliger Modus";
    boring_about: "Nothing looks like film: no perforation, no lines between frames", "Без эффекта плёнки: ни перфорации, ни полосок между кадрами", "Sin efecto de película: ni perforaciones ni líneas entre fotogramas", "Sem efeito de filme: nem perfurações nem linhas entre quadros", "Ohne Filmeffekt: keine Perforation, keine Linien zwischen Bildern";
    color_pictures: "Pictures in colour", "Кадры в цвете", "Imágenes en color", "Imagens em cores", "Bilder in Farbe";
    discord_size: "Size for Discord", "Размер для Discord", "Tamaño para Discord", "Tamanho para o Discord", "Größe für Discord";
    discord_size_about: "Without Nitro 20 MB can be sent", "Без Nitro можно отправить 20 МБ", "Sin Nitro se pueden enviar 20 MB", "Sem o Nitro dá para enviar 20 MB", "Ohne Nitro gehen 20 MB";
    folder_about: "Each game gets a folder in it", "Внутри будет папка на каждую игру", "Dentro habrá una carpeta por juego", "Dentro haverá uma pasta por jogo", "Darin bekommt jedes Spiel einen Ordner";
    other_disks: "Use other disks", "Запасные диски", "Usar otros discos", "Usar outros discos", "Andere Laufwerke nutzen";
    other_disks_about: "If the folder is full or out of reach. Otherwise the clip is lost", "Если в папке нет места или она недоступна. Иначе клип пропадёт", "Si la carpeta está llena o no disponible. Si no, el clip se pierde", "Se a pasta estiver cheia ou inacessível. Senão, o clipe se perde", "Wenn der Ordner voll oder nicht erreichbar ist. Sonst geht der Clip verloren";
    choose: "Choose", "Выбрать", "Elegir", "Escolher", "Auswählen";
    buffer_length: "Buffer length", "Длина буфера", "Duración del búfer", "Duração do buffer", "Länge des Puffers";
    buffer_length_about: "There is no going back further than this", "Дальше этого назад вернуться нельзя", "No se puede volver más atrás", "Não dá para voltar além disso", "Weiter zurück geht es nicht";
    will_take: "Memory it takes", "Займёт в памяти", "Memoria que ocupará", "Memória que ocupará", "Speicherbedarf";
    will_take_most(size): "Up to {size} in busy scenes", "В быстрых сценах до {size}", "Hasta {size} en escenas rápidas", "Até {size} em cenas rápidas", "In schnellen Szenen bis {size}";
    quality: "Quality", "Качество", "Calidad", "Qualidade", "Qualität";
    quality_about: "The higher, the larger the files", "Чем выше, тем крупнее файлы", "Cuanto más alta, más grandes los archivos", "Quanto maior, maiores os arquivos", "Je höher, desto größer die Dateien";
    low: "Economy", "Экономно", "Económica", "Econômica", "Sparsam";
    medium: "Normal", "Обычно", "Normal", "Normal", "Normal";
    high: "High", "Высоко", "Alta", "Alta", "Hoch";
    size: "Size", "Размер", "Tamaño", "Tamanho", "Größe";
    fps: "Frames per second", "Кадров в секунду", "Fotogramas por segundo", "Quadros por segundo", "Bilder pro Sekunde";
    codec: "Codec", "Кодек", "Códec", "Codec", "Codec";
    codec_about: "H.264 is larger but opens everywhere", "H.264 крупнее, зато открывается везде", "H.264 ocupa más, pero se abre en todas partes", "H.264 é maior, mas abre em todo lugar", "H.264 ist größer, läuft aber überall";
    codec_small: "Compact", "Экономный", "Compacto", "Compacto", "Kompakt";
    sources: "Sources", "Источники", "Fuentes", "Fontes", "Quellen";
    screen: "Screen", "Экран", "Pantalla", "Tela", "Bildschirm";
    screen_about: "Recorded while there is no game", "Пишется, когда игры нет", "Se graba cuando no hay juego", "Gravada quando não há jogo", "Wird aufgenommen, wenn kein Spiel läuft";
    screen_away: "Record the screen when the game is not in focus", "Записывать экран, когда игра не в фокусе", "Grabar la pantalla cuando el juego no está en primer plano", "Gravar a tela quando o jogo não está em foco", "Bildschirm aufnehmen, wenn das Spiel nicht im Vordergrund ist";
    screen_away_about: "Everything on it gets into the clip, messages too", "В клип попадёт всё, что на нём, и переписка тоже", "Todo lo que haya en ella entra en el clip, también los mensajes", "Tudo o que estiver nela entra no clipe, mensagens também", "Alles darauf kommt in den Clip, auch Nachrichten";
    microphone_about: "A track of its own and the common mix", "Отдельная дорожка и общий микс", "Pista propia y mezcla común", "Faixa própria e mixagem geral", "Eigene Spur und gemeinsamer Mix";
    main_screen: "Main screen", "Основной экран", "Pantalla principal", "Tela principal", "Hauptbildschirm";
    windows_default: "Windows default", "По умолчанию в Windows", "Predeterminado de Windows", "Padrão do Windows", "Windows-Standard";
    system: "System", "Система", "Sistema", "Sistema", "System";
    language: "Language", "Язык", "Idioma", "Idioma", "Sprache";
    language_about: "Of Clipper and what it shows of clips", "Интерфейс и подписи к событиям · Language", "Interfaz y nombres de eventos · Language", "Interface e nomes de eventos · Language", "Oberfläche und Ereignisnamen · Language";
    language_system: "As in Windows", "Как в Windows", "Como en Windows", "Como no Windows", "Wie in Windows";
    with_windows: "Start with Windows", "Запуск вместе с Windows", "Iniciar con Windows", "Iniciar com o Windows", "Mit Windows starten";
    updates: "Updates", "Обновления", "Actualizaciones", "Atualizações", "Updates";
    version(v): "Version {v}", "Версия {v}", "Versión {v}", "Versão {v}", "Version {v}";
    version_latest(v): "Version {v}, the latest", "Версия {v}, последняя", "Versión {v}, la última", "Versão {v}, a mais recente", "Version {v}, die neueste";
    version_checking: "Checking…", "Проверяю…", "Comprobando…", "Verificando…", "Wird geprüft…";
    version_loading(v, p): "Downloading version {v}: {p}%", "Скачиваю версию {v}: {p}%", "Descargando la versión {v}: {p} %", "Baixando a versão {v}: {p}%", "Version {v} wird geladen: {p} %";
    version_ready(v): "Version {v} goes in at the next start. Installing it now clears the buffer", "Версия {v} встанет при следующем запуске. Если сейчас, буфер очистится", "La versión {v} se instalará al próximo inicio. Si es ahora, se vacía el búfer", "A versão {v} entra na próxima inicialização. Se for agora, o buffer é limpo", "Version {v} kommt beim nächsten Start. Sofort leert es den Puffer";
    version_failed(v): "Version {v} did not work, so the one before is back", "Версия {v} не заработала, возвращена прежняя", "La versión {v} no funcionó y ha vuelto la anterior", "A versão {v} não funcionou, e a anterior voltou", "Version {v} lief nicht, die vorige ist zurück";
    version_locked(v): "Version {v} is out, but the folder of Clipper cannot be written", "Есть версия {v}, но в папку Clipper нельзя записать", "Hay una versión {v}, pero no se puede escribir en la carpeta de Clipper", "Há uma versão {v}, mas não dá para gravar na pasta do Clipper", "Version {v} ist da, aber in den Ordner von Clipper kann nicht geschrieben werden";
    version_error(e): "Could not check: {e}", "Не удалось проверить: {e}", "No se pudo comprobar: {e}", "Não foi possível verificar: {e}", "Prüfen nicht möglich: {e}";
    bad_signature: "the signature is wrong", "неверная подпись", "la firma no es correcta", "a assinatura está errada", "falsche Signatur";
    check_updates: "Check", "Проверить", "Comprobar", "Verificar", "Prüfen";
    install_update: "Install", "Установить", "Instalar", "Instalar", "Installieren";
    update_page: "Open the page", "Открыть страницу", "Abrir la página", "Abrir a página", "Seite öffnen";
    update_to(v): "Update to version {v}", "Обновить до версии {v}", "Actualizar a la versión {v}", "Atualizar para a versão {v}", "Auf Version {v} aktualisieren";
    updated_to(v): "Updated to version {v}", "Clipper обновлён до версии {v}", "Actualizado a la versión {v}", "Atualizado para a versão {v}", "Auf Version {v} aktualisiert";
    at_once: "Changes at once", "Меняется сразу", "Cambia al instante", "Muda na hora", "Wirkt sofort";
    will_restart: "The recorder will restart and the buffer will be cleared", "Рекордер перезапустится, буфер очистится", "El grabador se reiniciará y el búfer se vaciará", "O gravador vai reiniciar e o buffer será limpo", "Der Rekorder startet neu, der Puffer wird geleert";
    changed: "There are changes", "Есть изменения", "Hay cambios", "Há mudanças", "Es gibt Änderungen";
    revert: "Discard", "Отменить", "Descartar", "Descartar", "Verwerfen";
    apply: "Apply", "Применить", "Aplicar", "Aplicar", "Anwenden";
    press_keys: "Press a combination, Esc cancels", "Нажмите сочетание, Esc отменяет", "Pulsa una combinación, Esc cancela", "Pressione uma combinação, Esc cancela", "Kombination drücken, Esc bricht ab";
    press_keys_or_off: "Press a combination, Backspace turns off", "Нажмите сочетание, Backspace выключает", "Pulsa una combinación, Retroceso desactiva", "Pressione uma combinação, Backspace desativa", "Kombination drücken, Rücktaste schaltet aus";
    change_hotkey: "Change the hotkey", "Сменить горячую клавишу", "Cambiar el atajo", "Mudar o atalho", "Tastenkürzel ändern";
}

// The clips.
texts! {
    copy_file: "Copy file", "Копировать файл", "Copiar archivo", "Copiar arquivo", "Datei kopieren";
    rename: "Rename…", "Переименовать…", "Renombrar…", "Renomear…", "Umbenennen…";
    trim: "Trim…", "Обрезать…", "Recortar…", "Cortar…", "Kürzen…";
    bin: "Recycle Bin", "Корзина", "Papelera", "Lixeira", "Papierkorb";
    bin_back: "Back to the clips", "Назад к клипам", "Volver a los clips", "Voltar aos clipes", "Zurück zu den Clips";
    bin_windows: "Open in Windows", "Открыть в Windows", "Abrir en Windows", "Abrir no Windows", "In Windows öffnen";
    bin_empty: "No clips in the Recycle Bin", "В корзине нет клипов", "No hay clips en la papelera", "Não há clipes na Lixeira", "Keine Clips im Papierkorb";
    bin_about: "Clips you delete wait here until the Recycle Bin of Windows is emptied", "Удалённые клипы лежат здесь, пока не очищена корзина Windows", "Los clips borrados esperan aquí hasta que se vacíe la papelera de Windows", "Os clipes apagados ficam aqui até a Lixeira do Windows ser esvaziada", "Gelöschte Clips bleiben hier, bis der Papierkorb von Windows geleert wird";
    deleted_at(when): "deleted {when}", "удалён {when}", "borrado {when}", "apagado {when}", "gelöscht {when}";
    not_restored(e): "The clip is not restored: {e}", "Клип не восстановлен: {e}", "El clip no se restauró: {e}", "O clipe não foi restaurado: {e}", "Der Clip wurde nicht wiederhergestellt: {e}";
    for_discord: "Compress for Discord", "Сжать для Discord", "Comprimir para Discord", "Comprimir para o Discord", "Für Discord verkleinern";
    shrinking(name, percent): "Compressing “{name}” for Discord: {percent}%", "Сжимаю «{name}» для Discord: {percent}%", "Comprimiendo «{name}» para Discord: {percent} %", "Comprimindo “{name}” para o Discord: {percent}%", "„{name}“ wird für Discord verkleinert: {percent} %";
    shrunk(mb, height): "Copied, paste it in Discord · {mb:.1} MB · {height}p", "Скопировано, вставьте в Discord · {mb:.1} МБ · {height}p", "Copiado, pégalo en Discord · {mb:.1} MB · {height}p", "Copiado, cole no Discord · {mb:.1} MB · {height}p", "Kopiert, in Discord einfügen · {mb:.1} MB · {height}p";
    not_shrunk(e): "Not compressed: {e}", "Не сжато: {e}", "No se comprimió: {e}", "Não foi comprimido: {e}", "Nicht verkleinert: {e}";
    pick: "Select", "Выделить", "Seleccionar", "Selecionar", "Auswählen";
    picked: "Selected", "Выделен", "Seleccionado", "Selecionado", "Ausgewählt";
    picked_clips(clips, size): "Selected: {clips} · {size}", "Выделено: {clips} · {size}", "Seleccionado: {clips} · {size}", "Selecionado: {clips} · {size}", "Ausgewählt: {clips} · {size}";
    unpick: "Clear the selection", "Снять выделение", "Quitar la selección", "Limpar a seleção", "Auswahl aufheben";
    add_tags: "Add tags", "Добавить теги", "Añadir etiquetas", "Adicionar tags", "Tags hinzufügen";
    tags_apart: "Several are written with spaces", "Несколько пишутся через пробел", "Si son varias, sepáralas con espacios", "Várias são separadas por espaços", "Mehrere trennt man mit Leerzeichen";
    new_tag: "New tag…", "Новый тег…", "Nueva etiqueta…", "Nova tag…", "Neuer Tag…";
    show_clips: "Show clips", "Показать клипы", "Mostrar clips", "Mostrar clipes", "Clips anzeigen";
    drop_everywhere: "Remove from all clips", "Убрать из всех клипов", "Quitar de todos los clips", "Remover de todos os clipes", "Aus allen Clips entfernen";
    tag_actions: "Tag actions", "Действия с тегом", "Acciones de la etiqueta", "Ações da tag", "Aktionen für den Tag";
    clip_actions: "Clip actions", "Действия с клипом", "Acciones del clip", "Ações do clipe", "Aktionen für den Clip";
    list_not_saved(e): "The list of clips is not saved: {e}", "Список клипов не сохранён: {e}", "La lista de clips no se guardó: {e}", "A lista de clipes não foi salva: {e}", "Die Clipliste wurde nicht gespeichert: {e}";
    not_opened(path): "{path} does not open", "Не открывается {path}", "No se abre {path}", "{path} não abre", "{path} lässt sich nicht öffnen";
    clipboard_taken: "Another program holds the clipboard, try again", "Буфер обмена занят другой программой, попробуйте ещё раз", "Otro programa ocupa el portapapeles, inténtalo de nuevo", "Outro programa está usando a área de transferência, tente de novo", "Ein anderes Programm belegt die Zwischenablage, versuche es erneut";
    title_and_tags: "Name and tags", "Название и теги", "Nombre y etiquetas", "Nome e tags", "Name und Tags";
    title_hint: "Name #tag", "Название #тег", "Nombre #etiqueta", "Nome #tag", "Name #Tag";
    tags_hint: "Tags are written with #", "Теги пишутся через #", "Las etiquetas se escriben con #", "As tags são escritas com #", "Tags schreibt man mit #";
    tag_title(tag): "Tag #{tag}", "Тег #{tag}", "Etiqueta #{tag}", "Tag #{tag}", "Tag #{tag}";
    new_name: "New name", "Новое имя", "Nuevo nombre", "Novo nome", "Neuer Name";
    one_word: "One word without spaces", "Одно слово без пробелов", "Una palabra sin espacios", "Uma palavra sem espaços", "Ein Wort ohne Leerzeichen";
    tag_known: "There is such a tag already, they will become one", "Такой тег уже есть, они объединятся", "Esa etiqueta ya existe, se unirán", "Essa tag já existe, elas serão unidas", "Diesen Tag gibt es schon, sie werden vereint";
    tag_changes: "Changes in all clips", "Изменится во всех клипах", "Cambiará en todos los clips", "Vai mudar em todos os clipes", "Ändert sich in allen Clips";
    drop_tag(tag): "Remove #{tag}?", "Убрать #{tag}?", "¿Quitar #{tag}?", "Remover #{tag}?", "#{tag} entfernen?";
    drop_tag_about(clips): "{clips}: the files stay, only the tag goes", "{clips}: файлы останутся, пропадёт только тег", "{clips}: los archivos se quedan, solo se va la etiqueta", "{clips}: os arquivos ficam, só a tag some", "{clips}: Die Dateien bleiben, nur der Tag verschwindet";
    remove: "Remove", "Убрать", "Quitar", "Remover", "Entfernen";
    not_renamed(e): "The file is not renamed, it may be open: {e}", "Файл не переименован, возможно, он открыт: {e}", "El archivo no se renombró, puede que esté abierto: {e}", "O arquivo não foi renomeado, pode estar aberto: {e}", "Die Datei wurde nicht umbenannt, vielleicht ist sie geöffnet: {e}";
    as_grid: "Show as a grid", "Показать сеткой", "Ver en cuadrícula", "Ver em grade", "Als Raster zeigen";
    as_list: "Show as a list", "Показать списком", "Ver como lista", "Ver em lista", "Als Liste zeigen";
    search_hint: "Name, game or #tag", "Название, игра или #тег", "Nombre, juego o #etiqueta", "Nome, jogo ou #tag", "Name, Spiel oder #Tag";
    press_hotkey(keys): "Press {keys} at any moment to save a clip", "Нажмите {keys} в любой момент, чтобы сохранить клип", "Pulsa {keys} en cualquier momento para guardar un clip", "Pressione {keys} a qualquer momento para salvar um clipe", "Drücke jederzeit {keys}, um einen Clip zu speichern";
    no_clips: "No clips yet", "Клипов пока нет", "Aún no hay clips", "Ainda não há clipes", "Noch keine Clips";
    more(n): "{n} more", "Ещё {n}", "{n} más", "Mais {n}", "{n} weitere";
    fewer: "Show fewer", "Показать меньше", "Mostrar menos", "Mostrar menos", "Weniger anzeigen";
    nothing_found: "Nothing found", "Ничего не найдено", "No se encontró nada", "Nada encontrado", "Nichts gefunden";
    nothing_to_count: "Nothing to count yet", "Считать пока нечего", "Aún no hay nada que contar", "Ainda não há nada para contar", "Noch nichts zu zählen";
    stats_later: "Statistics come with the first clip", "Статистика появится с первым клипом", "Las estadísticas llegarán con el primer clip", "As estatísticas virão com o primeiro clipe", "Die Statistik beginnt mit dem ersten Clip";
    recorded: "recorded", "записано", "grabado", "gravado", "aufgenommen";
    footage(m): "≈{m:.0} m", "≈{m:.0} м", "≈{m:.0} m", "≈{m:.0} m", "≈{m:.0} m";
    footage_long(km): "≈{km:.1} km", "≈{km:.1} км", "≈{km:.1} km", "≈{km:.1} km", "≈{km:.1} km";
    of_film: "of film", "плёнки", "de película", "de filme", "Film";
    footage_about: "As much as cinema would need: 35 mm, 24 frames a second", "Столько ушло бы в кино: 35 мм, 24 кадра в секунду", "Lo que haría falta en el cine: 35 mm, 24 fotogramas por segundo", "O que o cinema gastaria: 35 mm, 24 quadros por segundo", "So viel bräuchte das Kino: 35 mm, 24 Bilder pro Sekunde";
    on_disk: "on the disk", "на диске", "en el disco", "no disco", "auf der Festplatte";
    games: "Games", "Игры", "Juegos", "Jogos", "Spiele";
    untagged(clips): "Without tags: {clips}", "Без тегов: {clips}", "Sin etiquetas: {clips}", "Sem tags: {clips}", "Ohne Tags: {clips}";
    not_counted(clips): "Not counting those deleted from the disk: {clips}", "Не считая удалённых с диска: {clips}", "Sin contar los borrados del disco: {clips}", "Sem contar os apagados do disco: {clips}", "Ohne die von der Festplatte gelöschten: {clips}";
    clip_frame: "Frame of the clip", "Кадр клипа", "Fotograma del clip", "Quadro do clipe", "Bild des Clips";
    from_sources: "Recorded", "Записано", "Grabado", "Gravado", "Inhalt";
    length: "Length", "Длина", "Duración", "Duração", "Länge";
    saved_at: "Saved", "Сохранён", "Guardado", "Salvo", "Gespeichert";
    file: "File", "Файл", "Archivo", "Arquivo", "Datei";
    hours(h, m): "{h} h {m} min", "{h} ч {m} мин", "{h} h {m} min", "{h} h {m} min", "{h} Std. {m} Min.";
    date(d, m, y, time): "{y}-{m}-{d}, {time}", "{d}.{m}.{y}, {time}", "{d}/{m}/{y}, {time}", "{d}/{m}/{y}, {time}", "{d}.{m}.{y}, {time}";
}

/// `клипа` for two of them.
pub fn clip_word(n: usize) -> &'static str {
    let forms = |one, more| if n == 1 { one } else { more };
    match lang::current() {
        Lang::En | Lang::Es => forms("clip", "clips"),
        Lang::Pt => forms("clipe", "clipes"),
        Lang::De => forms("Clip", "Clips"),
        Lang::Ru => match (n % 10, n % 100) {
            (_, 11..=14) => "клипов",
            (1, _) => "клип",
            (2..=4, _) => "клипа",
            _ => "клипов",
        },
    }
}

// Trimming.
texts! {
    trim_title: "Trim the clip", "Обрезать клип", "Recortar el clip", "Cortar o clipe", "Clip kürzen";
    cannot_trim(e): "The clip cannot be trimmed: {e}", "Клип не обрезать: {e}", "No se puede recortar el clip: {e}", "Não dá para cortar o clipe: {e}", "Der Clip lässt sich nicht kürzen: {e}";
    will_stay(time): "{time} will stay", "Останется {time}", "Quedará {time}", "Vai ficar {time}", "Es bleibt {time}";
    reading: "Reading the clip", "Читаю клип", "Leyendo el clip", "Lendo o clipe", "Clip wird gelesen";
    trim_hint: "← and → move the bright grip. The start goes to the nearest keyframe", "← и → двигают яркую ручку. Начало встаёт на ближайший опорный кадр", "← y → mueven el tirador claro. El inicio va al fotograma clave más cercano", "← e → movem a alça clara. O início vai para o quadro-chave mais próximo", "← und → bewegen den hellen Griff. Der Anfang springt zum nächsten Keyframe";
    open_clip: "Open the clip", "Открыть клип", "Abrir el clip", "Abrir o clipe", "Clip öffnen";
    trimming: "Trimming…", "Обрезаю…", "Recortando…", "Cortando…", "Kürze…";
    save_copy: "Save a copy", "Сохранить копию", "Guardar una copia", "Salvar uma cópia", "Kopie speichern";
    replace_clip: "Replace", "Заменить", "Reemplazar", "Substituir", "Ersetzen";
    replace_about: "The whole clip goes to the Recycle Bin", "Целый клип уйдёт в корзину", "El clip entero va a la papelera", "O clipe inteiro vai para a Lixeira", "Der ganze Clip kommt in den Papierkorb";
    start: "Start", "Начало", "Inicio", "Início", "Anfang";
    end: "End", "Конец", "Fin", "Fim", "Ende";
    no_frames: "The frames of this clip cannot be read. Open it to find the time you need", "Кадры этого клипа не читаются. Нужное время можно найти, открыв его", "No se pueden leer los fotogramas de este clip. Ábrelo para encontrar el momento", "Não dá para ler os quadros deste clipe. Abra-o para achar o momento", "Die Bilder dieses Clips sind nicht lesbar. Öffne ihn, um die Zeit zu finden";
    last_frame: "Last frame", "Последний кадр", "Último fotograma", "Último quadro", "Letztes Bild";
    first_frame: "First frame", "Первый кадр", "Primer fotograma", "Primeiro quadro", "Erstes Bild";
    clip_part: "Part of the clip", "Часть клипа", "Parte del clip", "Parte do clipe", "Teil des Clips";
    clip_not_opened: "The clip does not open", "Клип не открывается", "El clip no se abre", "O clipe não abre", "Der Clip lässt sich nicht öffnen";
    trimmed_not_listed(e): "The clip is trimmed but did not get into the list: {e}", "Клип обрезан, но не попал в список: {e}", "El clip se recortó, pero no entró en la lista: {e}", "O clipe foi cortado, mas não entrou na lista: {e}", "Der Clip ist gekürzt, fehlt aber in der Liste: {e}";
    not_trimmed(e): "The clip is not trimmed: {e}", "Клип не обрезан: {e}", "El clip no se recortó: {e}", "O clipe não foi cortado: {e}", "Der Clip wurde nicht gekürzt: {e}";
    not_our_clip: "this does not look like a clip of Clipper", "это не похоже на клип Clipper", "no parece un clip de Clipper", "não parece um clipe do Clipper", "das sieht nicht nach einem Clip von Clipper aus";
    file_unread(e): "the file cannot be read: {e}", "файл не читается: {e}", "no se puede leer el archivo: {e}", "não foi possível ler o arquivo: {e}", "die Datei ist nicht lesbar: {e}";
    no_index: "the index of the file does not come together", "индекс файла не собирается", "no se puede armar el índice del archivo", "não foi possível montar o índice do arquivo", "der Index der Datei lässt sich nicht erstellen";
    file_unwritten(e): "the file is not written: {e}", "файл не записан: {e}", "el archivo no se escribió: {e}", "o arquivo não foi gravado: {e}", "die Datei wurde nicht geschrieben: {e}";
}

/// The texts of the interface library itself.
pub fn locale() -> cpui::Locale {
    let mut l = cpui::Locale::en();
    (l.cancel, l.cut, l.copy, l.paste, l.select_all, l.clear, l.close) = (cancel(), cut(), copy(), paste(), select_all(), clear(), close());
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every error the recorder can send is found in the table: it is a program of its own, and
    /// only this keeps the two together.
    #[test]
    fn errors_of_the_recorder_are_known() {
        let sources = concat!(include_str!("../../recorder/src/main.rs"), include_str!("../../recorder/src/buffer.rs"), include_str!("../../recorder/src/places.rs"), include_str!("../../recorder/src/shrink.rs"));
        lang::choose("en");
        let all = [mark_gone, buffer_empty, no_room, no_header, wrong_place, no_libobs, no_video, no_audio, no_screen, no_encoder, encoder_stopped, writing_broke, muxer_failed, too_long, clip_unread, copy_unwritten, no_h264];
        let english = all.map(|f| f());
        for e in english {
            assert!(sources.contains(e), "{e}");
        }
        lang::choose("ru");
        for (e, f) in english.iter().zip(all) {
            assert_eq!(told(&format!("{e}: 5")), format!("{}: 5", f()));
        }
        assert_eq!((told("the buffer is empty"), told("os error: 5")), ("буфер пуст".to_owned(), "os error: 5".to_owned()));
        assert!(!sources.lines().any(|l| l.contains(|c| ('а'..='я').contains(&c))));
    }

    #[test]
    fn clips_are_counted() {
        let words = |tag| {
            lang::choose(tag);
            [1, 2, 5, 11, 21].map(clip_word)
        };
        assert_eq!(words("ru"), ["клип", "клипа", "клипов", "клипов", "клип"]);
        assert_eq!(words("pt-BR"), ["clipe", "clipes", "clipes", "clipes", "clipes"]);
        assert_eq!(words("de"), ["Clip", "Clips", "Clips", "Clips", "Clips"]);
    }
}
