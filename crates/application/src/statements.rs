//! Lectura local de extractos QIF y OFX/QFX. Solo analiza texto: no abre red ni
//! escribe nada; el resultado es la misma vista previa que el importador CSV.

use finanzas_domain::{CategoryRule, LocalDate, Money, Movement, MovementKind};

use crate::{CsvPreview, suggest_category};

/// Límite de movimientos por extracto, para no bloquear la interfaz con un archivo corrupto.
pub const MAX_STATEMENT_ENTRIES: usize = 20_000;

/// Cuenta que se asigna a lo importado desde extractos.
pub const IMPORT_ACCOUNT: &str = "importado";

/// El dominio exige categoría: lo que no se puede clasificar queda aquí para revisarlo.
pub const DEFAULT_CATEGORY: &str = "sin categoría";

struct RawEntry {
    line: usize,
    date: LocalDate,
    cents: i64,
    description: String,
    category: String,
}

/// Interpreta un importe como `-1.234,56`, `1,234.56`, `(12,50)` o `12 €`.
/// Devuelve céntimos con signo; `None` si no es un número claro.
pub fn parse_statement_amount(input: &str) -> Option<i64> {
    let mut text = input.trim().to_owned();
    let mut negative = false;
    if text.starts_with('(') && text.ends_with(')') {
        negative = true;
        text = text[1..text.len() - 1].to_owned();
    }
    let cleaned = text
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '€' | '$' | '£' | '+'))
        .collect::<String>();
    let cleaned = cleaned
        .strip_suffix("EUR")
        .or_else(|| cleaned.strip_suffix("USD"))
        .unwrap_or(&cleaned)
        .to_owned();
    let unsigned = if let Some(rest) = cleaned.strip_prefix('-') {
        negative = !negative;
        rest.to_owned()
    } else {
        cleaned
    };
    if unsigned.is_empty()
        || !unsigned
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        return None;
    }
    let last_dot = unsigned.rfind('.');
    let last_comma = unsigned.rfind(',');
    let decimal_at = match (last_dot, last_comma) {
        (Some(d), Some(c)) => Some(d.max(c)),
        (Some(i), None) | (None, Some(i)) => {
            let separator = unsigned.as_bytes()[i] as char;
            let occurrences = unsigned.matches(separator).count();
            let after = unsigned.len() - i - 1;
            // «1,234» y «1.234.567» son millares; «12,5» y «12.50» son decimales.
            if occurrences > 1 || after == 3 {
                None
            } else {
                Some(i)
            }
        }
        (None, None) => None,
    };
    let (whole, fraction) = match decimal_at {
        Some(i) => (&unsigned[..i], &unsigned[i + 1..]),
        None => (unsigned.as_str(), ""),
    };
    // Los millares deben venir en grupos de tres: «1.234.567» sí, «1,234,5» no.
    if whole.contains(['.', ',']) {
        let groups = whole.split(['.', ',']).collect::<Vec<_>>();
        let valid = !groups[0].is_empty()
            && groups[0].len() <= 3
            && groups[1..].iter().all(|group| group.len() == 3);
        if !valid {
            return None;
        }
    }
    let whole = whole.replace(['.', ','], "");
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    if fraction.len() > 2 || !fraction.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let euros: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let cents: i64 = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<i64>().ok()? * 10,
        _ => fraction.parse().ok()?,
    };
    let total = euros.checked_mul(100)?.checked_add(cents)?;
    Some(if negative { -total } else { total })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DayFirst {
    Yes,
    No,
    Unknown,
}

fn split_numeric_date(text: &str) -> Option<(u32, u32, u32, bool)> {
    // Devuelve (a, b, c, apóstrofo): a/b/c separados por / . - o ' con año al final o al principio.
    let apostrophe = text.contains('\'');
    let parts = text
        .split(|c: char| matches!(c, '/' | '.' | '-' | '\''))
        .map(|part| part.trim().parse::<u32>())
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if parts.len() == 3 {
        Some((parts[0], parts[1], parts[2], apostrophe))
    } else {
        None
    }
}

fn detect_day_first(dates: &[String]) -> DayFirst {
    let mut first_big = false;
    let mut second_big = false;
    for text in dates {
        if let Some((a, b, _, _)) = split_numeric_date(text) {
            if a > 31 {
                continue; // AAAA-MM-DD: no hay ambigüedad
            }
            first_big |= a > 12;
            second_big |= b > 12;
        }
    }
    match (first_big, second_big) {
        (true, false) => DayFirst::Yes,
        (false, true) => DayFirst::No,
        _ => DayFirst::Unknown,
    }
}

fn parse_qif_date(text: &str, day_first: DayFirst) -> Option<LocalDate> {
    let (a, b, c, apostrophe) = split_numeric_date(text)?;
    let (year, month, day) = if a > 31 {
        (a, b, c) // AAAA-MM-DD
    } else {
        let (day, month) = if day_first == DayFirst::No {
            (b, a)
        } else {
            (a, b)
        };
        let year = if c < 100 || apostrophe {
            2000 + c % 100
        } else {
            c
        };
        (year, month, day)
    };
    LocalDate::new(
        u16::try_from(year).ok()?,
        u8::try_from(month).ok()?,
        u8::try_from(day).ok()?,
    )
    .ok()
}

fn finish(
    entries: Vec<RawEntry>,
    mut notes: Vec<String>,
    mut errors: Vec<String>,
    existing: &[Movement],
    rules: &[CategoryRule],
) -> CsvPreview {
    let mut preview = CsvPreview {
        movements: Vec::new(),
        duplicates: 0,
        errors: Vec::new(),
        suggestions: Vec::new(),
    };
    preview.suggestions.append(&mut notes);
    preview.errors.append(&mut errors);
    for entry in entries {
        if entry.cents == 0 {
            preview
                .errors
                .push(format!("Movimiento {}: importe cero", entry.line));
            continue;
        }
        let kind = if entry.cents < 0 {
            MovementKind::Expense
        } else {
            MovementKind::Income
        };
        let description = if entry.description.trim().is_empty() {
            "Movimiento importado".to_owned()
        } else {
            entry.description.trim().to_owned()
        };
        let category = if entry.category.trim().is_empty() {
            let suggestion = suggest_category(rules, &description);
            if let Some(category) = &suggestion {
                preview.suggestions.push(format!(
                    "Movimiento {}: «{}» → categoría «{}»",
                    entry.line, description, category
                ));
            }
            suggestion.unwrap_or_else(|| DEFAULT_CATEGORY.to_owned())
        } else {
            entry.category.trim().to_owned()
        };
        let movement = match Movement::new(
            format!("import-{}", entry.line),
            IMPORT_ACCOUNT.to_owned(),
            category,
            description,
            kind,
            Money::from_cents(entry.cents.abs()),
            entry.date,
        ) {
            Ok(value) => value,
            Err(_) => {
                preview.errors.push(format!(
                    "Movimiento {}: faltan campos obligatorios",
                    entry.line
                ));
                continue;
            }
        };
        let duplicate = existing.iter().chain(preview.movements.iter()).any(|item| {
            item.account_id == movement.account_id
                && item.description == movement.description
                && item.kind == movement.kind
                && item.amount == movement.amount
                && item.occurred_on == movement.occurred_on
        });
        if duplicate {
            preview.duplicates += 1;
        } else {
            preview.movements.push(movement);
        }
    }
    preview
}

/// Analiza un QIF (`!Type:Bank`…): campos D fecha, T importe, P beneficiario, M nota, L categoría.
pub fn preview_qif(text: &str, existing: &[Movement], rules: &[CategoryRule]) -> CsvPreview {
    struct Record {
        line: usize,
        date: Option<String>,
        amount: Option<String>,
        payee: String,
        memo: String,
        category: String,
    }
    let mut records = Vec::<Record>::new();
    let mut current: Option<Record> = None;
    let mut errors = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim_end_matches(['\r', '\n']);
        let line = line.trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('!') {
            continue;
        }
        if line == "^" {
            if let Some(record) = current.take() {
                records.push(record);
            }
            continue;
        }
        let (code, value) = line.split_at(line.chars().next().map_or(0, char::len_utf8));
        let record = current.get_or_insert(Record {
            line: index + 1,
            date: None,
            amount: None,
            payee: String::new(),
            memo: String::new(),
            category: String::new(),
        });
        match code {
            "D" => record.date = Some(value.trim().to_owned()),
            "T" | "U" => {
                if record.amount.is_none() || code == "T" {
                    record.amount = Some(value.trim().to_owned());
                }
            }
            "P" => record.payee = value.trim().to_owned(),
            "M" => record.memo = value.trim().to_owned(),
            // «[Cuenta]» marca una transferencia, no una categoría.
            "L" if !value.trim_start().starts_with('[') => {
                record.category = value.split('/').next().unwrap_or("").trim().to_owned();
            }
            _ => {}
        }
    }
    if let Some(record) = current.take() {
        records.push(record);
    }
    if records.len() > MAX_STATEMENT_ENTRIES {
        errors.push(format!(
            "El extracto supera {MAX_STATEMENT_ENTRIES} movimientos; divídelo en partes"
        ));
        records.truncate(0);
    }
    let dates = records
        .iter()
        .filter_map(|r| r.date.clone())
        .collect::<Vec<_>>();
    let day_first = detect_day_first(&dates);
    let mut notes = Vec::new();
    if day_first == DayFirst::Unknown
        && dates
            .iter()
            .any(|d| split_numeric_date(d).is_some_and(|(a, _, _, _)| a <= 31))
    {
        notes.push(
            "Fechas ambiguas: se interpretaron como día/mes/año. Revísalas en la vista previa."
                .to_owned(),
        );
    }
    let mut entries = Vec::new();
    for record in records {
        let Some(date) = record
            .date
            .as_deref()
            .and_then(|d| parse_qif_date(d, day_first))
        else {
            errors.push(format!(
                "Movimiento en la línea {}: fecha inválida",
                record.line
            ));
            continue;
        };
        let Some(cents) = record.amount.as_deref().and_then(parse_statement_amount) else {
            errors.push(format!(
                "Movimiento en la línea {}: importe inválido",
                record.line
            ));
            continue;
        };
        let description = if record.payee.is_empty() {
            record.memo.clone()
        } else {
            record.payee.clone()
        };
        entries.push(RawEntry {
            line: record.line,
            date,
            cents,
            description,
            category: record.category,
        });
    }
    finish(entries, notes, errors, existing, rules)
}

fn tag_value<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let start = block.to_ascii_uppercase().find(&open)? + open.len();
    let rest = &block[start..];
    let end = rest.find(['<', '\n', '\r']).unwrap_or(rest.len());
    Some(rest[..end].trim())
}

/// Analiza OFX/QFX (SGML o XML): bloques `<STMTTRN>` con DTPOSTED, TRNAMT, NAME y MEMO.
pub fn preview_ofx(text: &str, existing: &[Movement], rules: &[CategoryRule]) -> CsvPreview {
    let upper = text.to_ascii_uppercase();
    let mut errors = Vec::new();
    let mut entries = Vec::new();
    let mut search_from = 0usize;
    let mut number = 0usize;
    while let Some(found) = upper[search_from..].find("<STMTTRN>") {
        let start = search_from + found + "<STMTTRN>".len();
        let end = upper[start..]
            .find("</STMTTRN>")
            .map(|i| start + i)
            .or_else(|| upper[start..].find("<STMTTRN>").map(|i| start + i))
            .or_else(|| upper[start..].find("</BANKTRANLIST>").map(|i| start + i))
            .unwrap_or(text.len());
        let block = &text[start..end];
        search_from = end;
        number += 1;
        if number > MAX_STATEMENT_ENTRIES {
            errors.push(format!(
                "El extracto supera {MAX_STATEMENT_ENTRIES} movimientos; divídelo en partes"
            ));
            entries.clear();
            break;
        }
        let date = tag_value(block, "DTPOSTED")
            .and_then(|value| value.get(..8))
            .and_then(|digits| {
                let year = digits.get(0..4)?.parse().ok()?;
                let month = digits.get(4..6)?.parse().ok()?;
                let day = digits.get(6..8)?.parse().ok()?;
                LocalDate::new(year, month, day).ok()
            });
        let Some(date) = date else {
            errors.push(format!("Movimiento {number}: fecha inválida"));
            continue;
        };
        let Some(cents) = tag_value(block, "TRNAMT").and_then(parse_statement_amount) else {
            errors.push(format!("Movimiento {number}: importe inválido"));
            continue;
        };
        let name = tag_value(block, "NAME").unwrap_or("");
        let memo = tag_value(block, "MEMO").unwrap_or("");
        let description = if name.is_empty() { memo } else { name };
        entries.push(RawEntry {
            line: number,
            date,
            cents,
            description: description.to_owned(),
            category: String::new(),
        });
    }
    if number == 0 {
        errors.push("No se encontraron movimientos (<STMTTRN>) en el archivo OFX".to_owned());
    }
    finish(entries, Vec::new(), errors, existing, rules)
}

#[cfg(test)]
mod tests {
    use finanzas_domain::{CategoryRule, MovementKind};

    use super::*;

    #[test]
    fn amounts_accept_spanish_and_english_formats() {
        let cases = [
            ("12,50", Some(1250)),
            ("12.50", Some(1250)),
            ("-1.234,56", Some(-123_456)),
            ("1,234.56", Some(123_456)),
            ("-1,234", Some(-123_400)),
            ("1.234.567", Some(123_456_700)),
            ("(12,50)", Some(-1250)),
            ("12 €", Some(1200)),
            ("+7,5", Some(750)),
            ("-0,05", Some(-5)),
            (",50", Some(50)),
            ("abc", None),
            ("", None),
            ("1,234,5", None),
            ("12,345", Some(1_234_500)),
            ("1.2.3,4.5", None),
        ];
        for (input, expected) in cases {
            assert_eq!(parse_statement_amount(input), expected, "entrada {input:?}");
        }
    }

    const QIF: &str = "!Type:Bank\nD03/12/2026\nT-62,30\nPSupermercado\nLalimentación\n^\nD05/12/2026\nT2.450,00\nPSalario\n^\nD13/12/2026\nT-18,50\nMCine con amigos\n^\n";

    #[test]
    fn qif_reads_records_and_detects_day_first_dates() {
        let preview = preview_qif(QIF, &[], &[]);
        assert!(preview.errors.is_empty(), "{:?}", preview.errors);
        assert_eq!(preview.movements.len(), 3);
        let first = &preview.movements[0];
        assert_eq!(first.occurred_on.to_iso8601(), "2026-12-03");
        assert_eq!(first.kind, MovementKind::Expense);
        assert_eq!(first.amount.cents(), 6_230);
        assert_eq!(first.category, "alimentación");
        assert_eq!(preview.movements[1].kind, MovementKind::Income);
        assert_eq!(preview.movements[2].description, "Cine con amigos");
        assert_eq!(preview.movements[2].occurred_on.to_iso8601(), "2026-12-13");
    }

    #[test]
    fn qif_detects_month_first_dates_and_warns_when_ambiguous() {
        let month_first = "D12/25/2026\nT-1\nPA\n^\n";
        let preview = preview_qif(month_first, &[], &[]);
        assert_eq!(preview.movements[0].occurred_on.to_iso8601(), "2026-12-25");
        let ambiguous = "D03/04/2026\nT-1\nPA\n^\n";
        let preview = preview_qif(ambiguous, &[], &[]);
        assert_eq!(preview.movements[0].occurred_on.to_iso8601(), "2026-04-03");
        assert!(preview.suggestions.iter().any(|s| s.contains("ambiguas")));
        let apostrophe = "D3/4'26\nT-1\nPA\n^\n";
        assert_eq!(
            preview_qif(apostrophe, &[], &[]).movements[0]
                .occurred_on
                .to_iso8601(),
            "2026-04-03"
        );
        let iso = "D2026-12-07\nT5\nPA\n^\n";
        assert_eq!(
            preview_qif(iso, &[], &[]).movements[0]
                .occurred_on
                .to_iso8601(),
            "2026-12-07"
        );
    }

    #[test]
    fn qif_reports_bad_records_and_skips_transfers_as_categories() {
        let text = "Dno-es-fecha\nT-1\nPA\n^\nD03/12/2026\nTabc\nPB\n^\nD03/12/2026\nT-9\nPC\nL[Ahorro]\n^\n";
        let preview = preview_qif(text, &[], &[]);
        assert_eq!(preview.errors.len(), 2);
        assert_eq!(preview.movements.len(), 1);
        assert_eq!(preview.movements[0].category, DEFAULT_CATEGORY);
    }

    #[test]
    fn qif_without_final_caret_and_with_rules_suggests_categories() {
        let rules = vec![
            CategoryRule::new(
                "r1".into(),
                "supermercado".into(),
                "alimentación".into(),
                true,
            )
            .unwrap(),
        ];
        let text = "D03/12/2026\nT-10\nPSupermercado Sol";
        let preview = preview_qif(text, &[], &rules);
        assert_eq!(preview.movements.len(), 1);
        assert_eq!(preview.movements[0].category, "alimentación");
        assert!(
            preview
                .suggestions
                .iter()
                .any(|s| s.contains("categoría «alimentación»"))
        );
    }

    #[test]
    fn imports_skip_duplicates_of_existing_movements() {
        let first = preview_qif(QIF, &[], &[]);
        let second = preview_qif(QIF, &first.movements, &[]);
        assert_eq!(second.movements.len(), 0);
        assert_eq!(second.duplicates, 3);
    }

    const OFX_SGML: &str = "OFXHEADER:100\nDATA:OFXSGML\n\n<OFX><BANKMSGSRSV1><STMTTRNRS><STMTRS><BANKTRANLIST>\n<STMTTRN>\n<TRNTYPE>DEBIT\n<DTPOSTED>20261203120000[0:GMT]\n<TRNAMT>-62.30\n<FITID>1\n<NAME>Supermercado\n<MEMO>Compra\n</STMTTRN>\n<STMTTRN>\n<TRNTYPE>CREDIT\n<DTPOSTED>20261205\n<TRNAMT>2450.00\n<FITID>2\n<MEMO>Nómina\n</STMTTRN>\n</BANKTRANLIST></STMTRS></STMTTRNRS></BANKMSGSRSV1></OFX>";

    #[test]
    fn ofx_reads_sgml_blocks() {
        let preview = preview_ofx(OFX_SGML, &[], &[]);
        assert!(preview.errors.is_empty(), "{:?}", preview.errors);
        assert_eq!(preview.movements.len(), 2);
        assert_eq!(preview.movements[0].description, "Supermercado");
        assert_eq!(preview.movements[0].amount.cents(), 6_230);
        assert_eq!(preview.movements[0].kind, MovementKind::Expense);
        assert_eq!(preview.movements[1].description, "Nómina");
        assert_eq!(preview.movements[1].occurred_on.to_iso8601(), "2026-12-05");
    }

    #[test]
    fn ofx_reads_xml_and_reports_problems() {
        let xml = "<OFX><STMTTRN><DTPOSTED>20261207</DTPOSTED><TRNAMT>-5,5</TRNAMT><NAME>Café</NAME></STMTTRN><STMTTRN><DTPOSTED>xx</DTPOSTED><TRNAMT>1</TRNAMT></STMTTRN><STMTTRN><DTPOSTED>20261208</DTPOSTED><TRNAMT>0.00</TRNAMT><NAME>Cero</NAME></STMTTRN></OFX>";
        let preview = preview_ofx(xml, &[], &[]);
        assert_eq!(preview.movements.len(), 1);
        assert_eq!(preview.movements[0].amount.cents(), 550);
        assert_eq!(preview.errors.len(), 2);
        assert!(preview_ofx("sin nada", &[], &[]).errors[0].contains("No se encontraron"));
    }
}
