//! A library of text symbols. A click puts a symbol on the clipboard.
use eframe::egui::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Panel {
    pub query: String,
    /// 0 shows every group, 1 and up show one group.
    pub group: usize,
    copied: Option<(String, Instant)>,
    /// Symbols of each group that the loaded fonts can draw, each only once.
    drawable: Vec<Vec<&'static str>>,
}

pub struct Group {
    pub en: &'static str,
    pub cs: &'static str,
    pub symbols: &'static [&'static str],
}

/// The groups of the library. Symbols without a glyph on this computer are left out.
pub const GROUPS: &[Group] = &[
    Group {
        en: "Arrows",
        cs: "Šipky",
        symbols: &[
            "←", "↑", "→", "↓", "↔", "↕", "↖", "↗", "↘", "↙", "↚", "↛", "↜", "↝", "↞", "↟", "↠",
            "↡", "↢", "↣", "↤", "↥", "↦", "↧", "↩", "↪", "↫", "↬", "↭", "↮", "↯", "↰", "↱", "↲",
            "↳", "↴", "↵", "↶", "↷", "↸", "↹", "↺", "↻", "⇄", "⇅", "⇆", "⇇", "⇈", "⇉", "⇊", "⇋",
            "⇌", "⇍", "⇎", "⇏", "⇐", "⇑", "⇒", "⇓", "⇔", "⇕", "⇖", "⇗", "⇘", "⇙", "⇚", "⇛", "⇜",
            "⇝", "⇞", "⇟", "⇠", "⇡", "⇢", "⇣", "⇤", "⇥", "⇦", "⇧", "⇨", "⇩", "⇪", "⇫", "⇬", "⇭",
            "⇮", "⇯", "⇰", "⇱", "⇲", "⇳", "⇴", "⇵", "⇶", "⇷", "⇸", "⇹", "⇺", "⇻", "⇼", "⇽", "⇾",
            "⇿", "⟵", "⟶", "⟷", "⟸", "⟹", "⟺", "⟻", "⟼", "⟽", "⟾", "⟿", "➔", "➜", "➝", "➞", "➟",
            "➠", "➡", "➢", "➣", "➤", "➥", "➦", "➧", "➨", "➩", "➪", "➫", "➬", "➭", "➮", "➯", "➱",
            "➲", "➳", "➴", "➵", "➶", "➷", "➸", "➹", "➺", "➻", "➼", "➽", "➾", "⬅", "⬆", "⬇", "⬈",
            "⬉", "⬊", "⬋", "⬌", "⬍", "⬎", "⬏", "⤴", "⤵", "⤶", "⤷", "⤸", "⤹", "⤺", "⤻",
        ],
    },
    Group {
        en: "Math",
        cs: "Matematika",
        symbols: &[
            "+", "−", "×", "÷", "±", "∓", "=", "≠", "≈", "≉", "≡", "≢", "<", ">", "≤", "≥", "≦",
            "≧", "≪", "≫", "≺", "≻", "≼", "≽", "∝", "∞", "√", "∛", "∜", "∑", "∏", "∐", "∫", "∬",
            "∭", "∮", "∂", "∆", "∇", "∈", "∉", "∋", "∌", "∩", "∪", "⊂", "⊃", "⊄", "⊆", "⊇", "⊊",
            "⊋", "⊌", "⊍", "⊎", "⊏", "⊐", "⊑", "⊒", "∧", "∨", "¬", "∀", "∃", "∄", "∅", "∖", "∠",
            "∡", "∢", "⊥", "∥", "≅", "≐", "≑", "≒", "≓", "≔", "≕", "≖", "≗", "≘", "≙", "≚", "≛",
            "≜", "≝", "≞", "≟", "∴", "∵", "∷", "∼", "∽", "∾", "∿", "≀", "≁", "≂", "≃", "≄", "≆",
            "≇", "≊", "≋", "≌", "≍", "≎", "≏", "≣", "≨", "≩", "≬", "≭", "≮", "≯", "≰", "≱", "≲",
            "≳", "≴", "≵", "≶", "≷", "≸", "≹", "≺", "⊢", "⊣", "⊤", "⊥", "⊦", "⊧", "⊨", "⊩", "⊪",
            "⊫", "⊬", "⊭", "⊮", "⊯", "⊕", "⊖", "⊗", "⊘", "⊙", "⊚", "⊛", "⊜", "⊝", "⊞", "⊟", "⊠",
            "⊡", "⌈", "⌉", "⌊", "⌋", "⟨", "⟩", "∥", "∦", "∛", "ℵ", "ℶ", "%", "‰", "‱", "°", "′",
            "″", "‴",
        ],
    },
    Group {
        en: "Currency",
        cs: "Měny",
        symbols: &[
            "$", "€", "£", "¥", "₽", "₩", "₹", "₺", "₴", "₡", "₦", "₱", "₪", "₫", "₭", "₮", "₲",
            "₵", "₸", "₼", "₾", "₿", "¢", "¤", "﷼", "৳", "₨", "ƒ", "₥", "₠", "₢", "₣", "₤", "₧",
            "₯", "₰", "₳", "₶", "₷", "₻", "₿",
        ],
    },
    Group {
        en: "Quotes",
        cs: "Uvozovky",
        symbols: &[
            "“", "”", "„", "‟", "‘", "’", "‚", "‛", "«", "»", "‹", "›", "–", "—", "‒", "―", "…",
            "·", "•", "‣", "⁃", "∙", "⋅", "…", "†", "‡", "§", "¶", "©", "®", "™", "℠", "⁂", "※",
            "⁎", "⁑", "⁓", "⁔", "⁕", "¡", "¿", "⁇", "⁈", "⁉", "‼", "‽", "…", ".", ",", ";", ":",
            "!", "?", "(", ")", "[", "]", "{", "}", "«", "»", "/", "\\", "|", "~", "_", "^", "@",
            "#", "&", "*",
        ],
    },
    Group {
        en: "Stars",
        cs: "Hvězdy",
        symbols: &[
            "★", "☆", "✦", "✧", "✩", "✪", "✫", "✬", "✭", "✮", "✯", "✰", "✱", "✲", "✳", "✴", "✵",
            "✶", "✷", "✸", "✹", "❂", "❉", "❋", "⚝", "✺", "✻", "✼", "✽", "❃", "❇", "❈", "✓", "✔",
            "☑", "✗", "✘", "✕", "✖", "☒", "☓", "✚", "✛", "✜", "✝", "✞", "✟", "✠", "✡", "❌", "❎",
            "✅", "☐", "☑", "☒", "◉", "⊙", "⦿", "♀", "♂", "⚥", "⚦", "⚧",
        ],
    },
    Group {
        en: "Shapes",
        cs: "Tvary",
        symbols: &[
            "■", "□", "▪", "▫", "▬", "▭", "▮", "▯", "▲", "△", "▼", "▽", "▶", "▷", "◀", "◁", "◆",
            "◇", "◈", "◊", "○", "●", "◯", "◌", "◍", "◎", "◐", "◑", "◒", "◓", "◔", "◕", "◖", "◗",
            "◘", "◙", "◚", "◛", "◜", "◝", "◞", "◟", "◠", "◡", "◢", "◣", "◤", "◥", "◦", "◧", "◨",
            "◩", "◪", "◫", "◬", "◭", "◮", "⬛", "⬜", "⬟", "⬢", "⬣", "⬤", "⬥", "⬦", "⬧", "⬨", "⬩",
            "⬪", "⬫", "⌂", "⏣", "◊",
        ],
    },
    Group {
        en: "Numbers",
        cs: "Čísla",
        symbols: &[
            "½", "⅓", "⅔", "¼", "¾", "⅕", "⅖", "⅗", "⅘", "⅙", "⅚", "⅛", "⅜", "⅝", "⅞", "⅐", "⅑",
            "⅒", "⅟", "⁰", "¹", "²", "³", "⁴", "⁵", "⁶", "⁷", "⁸", "⁹", "⁺", "⁻", "⁼", "⁽", "⁾",
            "ⁿ", "₀", "₁", "₂", "₃", "₄", "₅", "₆", "₇", "₈", "₉", "₊", "₋", "₌", "₍", "₎", "①",
            "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨", "⑩", "⑪", "⑫", "⑬", "⑭", "⑮", "⑯", "⑰", "⑱",
            "⑲", "⑳", "⑴", "⑵", "⑶", "⑷", "⑸", "⑹", "⑺", "⑻", "⑼", "⑽", "⑾", "⑿", "⒀", "⒁", "⒂",
            "ⅰ", "ⅱ", "ⅲ", "ⅳ", "ⅴ", "ⅵ", "ⅶ", "ⅷ", "ⅸ", "ⅹ", "Ⅺ", "Ⅻ", "№", "℔", "℥",
        ],
    },
    Group {
        en: "Greek",
        cs: "Řečtina",
        symbols: &[
            "Α", "Β", "Γ", "Δ", "Ε", "Ζ", "Η", "Θ", "Ι", "Κ", "Λ", "Μ", "Ν", "Ξ", "Ο", "Π", "Ρ",
            "Σ", "Τ", "Υ", "Φ", "Χ", "Ψ", "Ω", "α", "β", "γ", "δ", "ε", "ζ", "η", "θ", "ι", "κ",
            "λ", "μ", "ν", "ξ", "ο", "π", "ρ", "ς", "σ", "τ", "υ", "φ", "χ", "ψ", "ω", "ϑ", "ϒ",
            "ϖ", "ϰ", "ϱ", "ϵ", "ϕ",
        ],
    },
    Group {
        en: "Music",
        cs: "Hudba",
        symbols: &[
            "♪", "♫", "♬", "♭", "♮", "♯", "⏏", "⏩", "⏪", "⏭", "⏮", "⏯", "⏸", "⏹", "⏺", "⏱", "⏲",
            "⏰", "⌛", "⌚", "♩", "♭", "♯",
        ],
    },
    Group {
        en: "Nature",
        cs: "Příroda",
        symbols: &[
            "☀", "☁", "☂", "☃", "☄", "☾", "☽", "❄", "❅", "❆", "☔", "☕", "☘", "☠", "☢", "☣", "☮",
            "☯", "☺", "☻", "☹", "♨", "♻", "♼", "♽", "⚐", "⚑", "⚑", "⚘", "⚙", "⚚", "⚛", "⚜", "⚠",
            "⚡", "⛄", "⛅", "⛆", "⛇", "⛈", "⛰", "⛱", "⛲", "⛳", "⛵", "⛺", "⛽", "☘",
        ],
    },
    Group {
        en: "Cards",
        cs: "Karty",
        symbols: &[
            "♠", "♡", "♢", "♣", "♤", "♥", "♦", "♧", "♚", "♛", "♜", "♝", "♞", "♟", "♔", "♕", "♖",
            "♗", "♘", "♙", "☗", "☖", "⚀", "⚁", "⚂", "⚃", "⚄", "⚅",
        ],
    },
    Group {
        en: "Technical",
        cs: "Technické",
        symbols: &[
            "⌘", "⌥", "⌦", "⌧", "⌫", "⌨", "⎋", "⏎", "⏏", "⌃", "⌄", "⌅", "⌆", "⌇", "⌌", "⌍", "⌎",
            "⌏", "⌐", "⌑", "⌒", "⌓", "⌔", "⌕", "⌖", "⌗", "⌙", "⌠", "⌡", "⌢", "⌣", "⌤", "⌥", "⌦",
            "⌧", "⍽", "␀", "␁", "␂", "␃", "␄", "␅", "␆", "␇", "␈", "␉", "␊", "␋", "␌", "␍", "␎",
            "␏", "␐", "␑", "␒", "␓", "␔", "␕", "␖", "␗", "␘", "␙", "␚", "␛", "␜", "␝", "␞", "␟",
            "␠", "␡", "℀", "℁", "ℂ", "℃", "℄", "℅", "℆", "ℇ", "℈", "℉", "ℊ", "ℋ", "ℌ", "ℍ", "ℎ",
            "ℏ", "ℐ", "ℑ", "ℒ", "ℓ", "ℕ", "№", "℗", "℘", "ℙ", "ℚ", "ℛ", "ℜ", "ℝ", "℞", "℟", "℠",
            "℡", "™", "℣", "ℤ", "Ω", "℧", "ℨ", "℩", "Å", "ℬ",
        ],
    },
];

fn drawable(ctx: &Context) -> Vec<Vec<&'static str>> {
    let font = FontId::proportional(17.);
    let mut seen = std::collections::HashSet::new();
    let mut keep = |s: &&'static str| seen.insert(*s) && ctx.fonts(|f| f.has_glyphs(&font, s));
    let groups = GROUPS.iter();
    groups.map(|g| g.symbols.iter().copied().filter(&mut keep).collect()).collect()
}

/// Finds a pasted symbol, or a whole group by its name.
fn shown(p: &Panel) -> Vec<&'static str> {
    let query = p.query.trim().to_lowercase();
    let mut out = Vec::new();
    for (i, (g, symbols)) in GROUPS.iter().zip(&p.drawable).enumerate() {
        if query.is_empty() && p.group != 0 && p.group != i + 1 {
            continue;
        }
        let named = [g.en, g.cs].iter().any(|n| n.to_lowercase().contains(&query));
        out.extend(symbols.iter().filter(|s| named || s.to_lowercase().contains(&query)));
    }
    out
}

pub fn ui(ui: &mut Ui, en: bool, p: &mut Panel) {
    let label = |c: &'static str, e: &'static str| if en { e } else { c };
    let small = ui.available_width() < 470.;
    if p.drawable.is_empty() {
        p.drawable = drawable(ui.ctx());
    }
    ui.horizontal(|ui| {
        ui.add(
            TextEdit::singleline(&mut p.query)
                .hint_text(label("Hledat symbol", "Search symbols"))
                .desired_width(ui.available_width() - if small { 0. } else { 120. })
                .margin(vec2(9., 6.)),
        );
    });
    ui.add_space(6.);
    let mut tabs: Vec<&str> = Vec::with_capacity(GROUPS.len() + 1);
    tabs.push(label("Vše", "All"));
    for g in GROUPS {
        tabs.push(if en { g.en } else { g.cs });
    }
    ui.horizontal_wrapped(|ui| {
        for (i, name) in tabs.iter().enumerate() {
            let on = p.group == i;
            let mut text = RichText::new(*name).size(12.);
            if on {
                text = text.color(Color32::from_gray(12));
            }
            let mut button = Button::new(text);
            if on {
                button = button.fill(Color32::from_gray(245));
            }
            if ui.add(button).clicked() {
                p.group = i;
            }
        }
    });
    ui.add_space(6.);
    let list = shown(p);
    let count = match list.len() {
        1 => label("1 symbol", "1 symbol").to_owned(),
        n if en => format!("{n} symbols"),
        n => format!("{n} symbolů"),
    };
    let copied = p
        .copied
        .as_ref()
        .filter(|(_, at)| at.elapsed() < Duration::from_millis(1400))
        .map(|(s, _)| s.clone());
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(count)
                .size(12.)
                .color(ui.visuals().weak_text_color()),
        );
        if let Some(s) = copied {
            ui.label(
                RichText::new(format!("{} {s}", label("Zkopírováno", "Copied")))
                    .size(12.)
                    .color(ui.visuals().selection.bg_fill),
            );
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
    });
    if list.is_empty() {
        ui.label(label("Takový symbol tu není.", "No such symbol here."));
        return;
    }
    let cell = if small { 30. } else { 34. };
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for s in list {
                    let r = ui.add(
                        Button::new(RichText::new(s).size(17.)).min_size(vec2(cell, cell * 0.85)),
                    );
                    if r.on_hover_text(s).clicked() {
                        ui.ctx().copy_text(s.to_owned());
                        p.copied = Some((s.to_owned(), Instant::now()));
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                }
            });
        });
}

#[test]
fn symbols_are_found_by_group_or_by_themselves() {
    let ctx = Context::default();
    let mut p = Panel::default();
    let _ = ctx.run(Default::default(), |ctx| p.drawable = drawable(ctx));
    let all = shown(&p);
    assert!(all.len() > 200);
    let once: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(once.len(), all.len());
    for query in ["Math", "matem"] {
        p.query = query.into();
        assert!(shown(&p).contains(&"+") && !shown(&p).contains(&"€"), "{query}");
    }
    p.query = "€".into();
    assert_eq!(shown(&p), ["€"]);
}
