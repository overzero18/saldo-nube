//! Punto de entrada de escritorio. No abre red ni persiste datos sin desbloqueo explícito.
use finanzas_application::insights::{
    CATEGORY_PALETTE_LEN, SplitError, apply_recategorization, category_color_index,
    compare_expenses, envelope_summary, month_expenses_by_category, month_summary, monthly_series,
    percent_change, plan_recategorization, shift_month, split_movement,
};
use finanzas_application::recurring::{DuePlan, apply_due, forecast_scheduled, plan_due};
use finanzas_application::statements::{preview_ofx, preview_qif};
use finanzas_application::{
    CsvPreview, LedgerRepository, beneficiaries, calculate_current_summary,
    change_category_rule_state, export_movements_csv, filter_movements_advanced, preview_csv,
    reconcile_movement, reconciliation_totals, record_bank_offer, record_category_budget,
    record_category_rule, record_movement, record_portfolio_holding, record_savings_goal,
    record_subscription, remove_movement, revise_movement, suggest_category, undo_reconciliation,
};
use finanzas_domain::{
    BankOffer, BillingFrequency, CategoryBudget, CategoryRule, LocalDate, Money, Movement,
    MovementKind, PortfolioHolding, Reconciliation, RecurringMovement, SavingsGoal, Subscription,
};
use finanzas_infrastructure::{SqlCipherLedger, SqlCipherLedgerError};
use slint::{ModelRc, VecModel};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::PathBuf,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};
slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {
    build_window()?.run()
}

/// Crea la ventana con todos los callbacks conectados. Separada de `main` para
/// poder dirigirla sin abrir un bucle de eventos propio (pruebas visuales).
pub fn build_window() -> Result<AppWindow, slint::PlatformError> {
    let window = AppWindow::new()?;
    let today = today_iso();
    window.set_date_input(today.clone().into());
    window.set_subscription_date_input(today.clone().into());
    window.set_holding_date_input(today.clone().into());
    window.set_bank_date_input(today.clone().into());
    window.set_budget_year_input(today[0..4].into());
    window.set_budget_month_input(today[5..7].trim_start_matches('0').into());
    window.set_view_year(today[0..4].parse().unwrap_or(2026));
    window.set_view_month(today[5..7].parse().unwrap_or(1));
    window.set_month_label(month_label(window.get_view_year(), window.get_view_month()).into());
    // Deja que el compositor ajuste la ventana al área útil del monitor al arrancar.
    // No es pantalla completa: conserva la barra del sistema y los controles de ventana.
    window.window().set_maximized(true);
    let weak = window.as_weak();
    window.on_toggle_theme(move || {
        if let Some(w) = weak.upgrade() {
            w.set_dark_mode(!w.get_dark_mode())
        }
    });
    let weak = window.as_weak();
    window.on_navigate(move |section| {
        let Some(w) = weak.upgrade() else { return };
        w.set_active_section(section);
        if section != 0 && !w.get_is_unlocked() {
            w.set_unlock_open(true);
            w.set_unlock_status("Desbloquea primero tu espacio local".into());
        }
    });
    let ledger = Rc::new(RefCell::new(None::<SqlCipherLedger>));
    let month_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_change_month(move |delta| {
        let Some(w) = weak.upgrade() else { return };
        let (year, month) = shift_month(
            w.get_view_year().clamp(1, 9999) as u16,
            w.get_view_month().clamp(1, 12) as u8,
            delta,
        );
        w.set_view_year(i32::from(year));
        w.set_view_month(i32::from(month));
        if let Some(active) = month_ledger.borrow().as_ref() {
            refresh_dashboard(&w, active);
        } else {
            w.set_month_label(month_label(i32::from(year), i32::from(month)).into());
        }
    });
    let current_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_current_month(move || {
        let Some(w) = weak.upgrade() else { return };
        let today = today_iso();
        w.set_view_year(today[0..4].parse().unwrap_or(2026));
        w.set_view_month(today[5..7].parse().unwrap_or(1));
        if let Some(active) = current_ledger.borrow().as_ref() {
            refresh_dashboard(&w, active);
        }
    });
    let prepare_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_prepare_split(move |number| {
        let Some(w) = weak.upgrade() else { return };
        let active = prepare_ledger.borrow();
        let Some(active) = active.as_ref() else {
            w.set_unlock_open(true);
            w.set_unlock_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let Some(movement) = parse_movement_position(number.as_str())
            .ok()
            .and_then(|position| {
                movement_at_position(active.list_movements().unwrap_or_default(), position)
            })
        else {
            return;
        };
        w.set_split_original_text(
            format!(
                "Movimiento n.º {} · {} · {} · {}",
                number.trim(),
                movement.occurred_on.to_iso8601(),
                movement.description,
                money(movement.amount)
            )
            .into(),
        );
        w.set_split_category_1(movement.category.clone().into());
        for setter in [
            AppWindow::set_split_amount_1,
            AppWindow::set_split_amount_2,
            AppWindow::set_split_amount_3,
            AppWindow::set_split_category_2,
            AppWindow::set_split_category_3,
        ] {
            setter(&w, "".into());
        }
        w.set_split_status("".into());
        w.set_split_open(true);
    });
    let split_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_split_movement(move |number, c1, a1, c2, a2, c3, a3| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = split_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_split_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let Some(original) = parse_movement_position(number.as_str())
            .ok()
            .and_then(|position| {
                movement_at_position(active.list_movements().unwrap_or_default(), position)
            })
        else {
            w.set_split_status("Selecciona un movimiento válido".into());
            return;
        };
        let mut parts = Vec::new();
        for (category, amount, required) in [
            (c1.to_string(), a1.to_string(), true),
            (c2.to_string(), a2.to_string(), true),
            (c3.to_string(), a3.to_string(), false),
        ] {
            if !required && category.trim().is_empty() && amount.trim().is_empty() {
                continue;
            }
            match parse_amount(&amount) {
                Ok(value) => parts.push((category, value)),
                Err(error) => {
                    w.set_split_status(error.into());
                    return;
                }
            }
        }
        let total: i64 = parts.iter().map(|(_, amount)| amount.cents()).sum();
        if total != original.amount.cents() {
            w.set_split_status(
                format!(
                    "Las partes suman {} y el movimiento tiene {}",
                    money(Money::from_cents(total)),
                    money(original.amount)
                )
                .into(),
            );
            return;
        }
        let mut counter = 0u32;
        let result = split_movement(active, &original.id, &parts, || {
            counter += 1;
            format!("{}-{counter}", movement_id())
        });
        match result {
            Ok(_) => {
                w.set_split_status("".into());
                w.set_split_open(false);
                w.set_selected_movement_number("".into());
                refresh_dashboard(&w, active);
            }
            Err(SplitError::NotFound) => w.set_split_status("No se encontró el movimiento".into()),
            Err(SplitError::Invalid(message)) => w.set_split_status(message.into()),
            Err(SplitError::Storage(_)) => w.set_split_status(
                "No se pudo completar la división. Revisa la lista de movimientos".into(),
            ),
        }
    });
    let export_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_export_csv(move |path| {
        let Some(w) = weak.upgrade() else { return };
        let active = export_ledger.borrow();
        let Some(active) = active.as_ref() else {
            w.set_export_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let path = PathBuf::from(path.as_str());
        if path.as_os_str().is_empty() || path.exists() {
            w.set_export_status("Indica una ruta nueva; no se sobrescribió ningún archivo".into());
            return;
        }
        match fs::write(
            &path,
            export_movements_csv(&active.list_movements().unwrap_or_default()),
        ) {
            Ok(()) => w.set_export_status("CSV exportado localmente".into()),
            Err(_) => w.set_export_status("No se pudo escribir el CSV".into()),
        }
    });
    let filter_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_filter_movements(move |text, account, category, kind, year, month| {
        let Some(w) = weak.upgrade() else { return };
        let active = filter_ledger.borrow();
        let Some(active) = active.as_ref() else {
            return;
        };
        let kind = match kind.trim().to_lowercase().as_str() {
            "gasto" => Some(MovementKind::Expense),
            "ingreso" => Some(MovementKind::Income),
            _ => None,
        };
        let year = year.trim().parse::<u16>().ok();
        let month = month
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|value| *value >= 1 && *value <= 12);
        let items = filter_movements_advanced(
            &active.list_movements().unwrap_or_default(),
            &text,
            &account,
            &category,
            kind,
            year,
            month,
        );
        let all = active.list_movements().unwrap_or_default();
        let reconciled = reconciled_ids(active);
        w.set_movement_rows(ModelRc::new(VecModel::from(movement_rows(
            &all,
            &items,
            &reconciled,
        ))));
        w.set_movement_list_text(if items.is_empty() {
            "No hay coincidencias.".into()
        } else {
            format!("{} movimientos", items.len()).into()
        });
        if let Ok(summary) = finanzas_domain::BudgetSummary::from_movements(&items) {
            w.set_period_report_text(
                format!(
                    "Ingresos: {} · Gastos: {} · Resultado: {}",
                    money(summary.income),
                    money(summary.expenses),
                    money(summary.balance().unwrap_or(Money::ZERO))
                )
                .into(),
            );
        }
    });
    let csv_preview = Rc::new(RefCell::new(None::<CsvPreview>));
    let preview_ledger = Rc::clone(&ledger);
    let preview_state = Rc::clone(&csv_preview);
    let weak = window.as_weak();
    window.on_preview_csv(move |path| {
        let Some(w) = weak.upgrade() else { return };
        let active = preview_ledger.borrow();
        let Some(active) = active.as_ref() else {
            w.set_csv_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let text_file = match read_statement_file(path.as_str()) {
            Ok(value) => value,
            Err(message) => {
                w.set_csv_status(message.into());
                return;
            }
        };
        let existing = active.list_movements().unwrap_or_default();
        let rules = active.list_category_rules().unwrap_or_default();
        let extension = std::path::Path::new(path.as_str())
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_lowercase)
            .unwrap_or_default();
        let preview = match extension.as_str() {
            "qif" => preview_qif(&text_file, &existing, &rules),
            "ofx" | "qfx" => preview_ofx(&text_file, &existing, &rules),
            _ => preview_csv(&text_file, &existing, &rules),
        };
        let text = format!(
            "Movimientos válidos: {} · duplicados omitidos: {}\nCategorías propuestas:\n{}\nErrores:\n{}",
            preview.movements.len(),
            preview.duplicates,
            preview.suggestions.join("\n"),
            preview.errors.join("\n")
        );
        w.set_csv_preview_text(text.into());
        w.set_csv_status(if preview.errors.is_empty() {
            "Vista previa lista; confirma para guardar.".into()
        } else {
            "Corrige los errores antes de importar; no se guardará nada.".into()
        });
        *preview_state.borrow_mut() = Some(preview);
    });
    let confirm_ledger = Rc::clone(&ledger);
    let confirm_state = Rc::clone(&csv_preview);
    let weak = window.as_weak();
    window.on_confirm_csv_import(move || {
        let Some(w) = weak.upgrade() else { return };
        let mut active = confirm_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_csv_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let Some(preview) = confirm_state.borrow_mut().take() else {
            w.set_csv_status("Genera una vista previa antes de confirmar".into());
            return;
        };
        if !preview.errors.is_empty() {
            w.set_csv_status("El CSV contiene errores; no se importó nada".into());
            return;
        }
        let mut movements = preview.movements;
        for movement in &mut movements {
            movement.id = movement_id();
        }
        let count = movements.len();
        if active.save_movements_atomically(movements).is_err() {
            w.set_csv_status("No se pudo guardar el CSV; no se importó nada".into());
            return;
        }
        refresh_dashboard(&w, active);
        w.set_csv_status(format!("Importados {count} movimientos locales").into());
    });
    let recurring_plan = Rc::new(RefCell::new(DuePlan::default()));
    let recurring_save_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_save_recurring(
        move |kind, frequency, description, amount, category, date| {
            let Some(w) = weak.upgrade() else { return };
            let mut active = recurring_save_ledger.borrow_mut();
            let Some(active) = active.as_mut() else {
                w.set_recurring_status("Desbloquea primero tu espacio local".into());
                return;
            };
            let built = parse_amount(&amount).and_then(|amount| {
                RecurringMovement::new(
                    recurring_id(),
                    "general".into(),
                    category.trim().into(),
                    description.trim().into(),
                    if kind == 1 {
                        MovementKind::Income
                    } else {
                        MovementKind::Expense
                    },
                    amount,
                    if frequency == 1 {
                        BillingFrequency::Yearly
                    } else {
                        BillingFrequency::Monthly
                    },
                    parse_date(&date)?,
                )
                .map_err(|_| "Completa descripción, categoría e importe".to_string())
            });
            match built {
                Ok(item) => match active.save_recurring_movement(item) {
                    Ok(()) => {
                        w.set_recurring_description_input("".into());
                        w.set_recurring_amount_input("".into());
                        w.set_recurring_status("Recurrente guardado".into());
                        refresh_dashboard(&w, active);
                        refresh_recurring(&w, active);
                    }
                    Err(_) => w.set_recurring_status("No se pudo guardar el recurrente".into()),
                },
                Err(message) => w.set_recurring_status(message.into()),
            }
        },
    );
    let recurring_delete_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_delete_recurring(move |number| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = recurring_delete_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_recurring_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let list = active.list_recurring_movements().unwrap_or_default();
        let Some(item) = number
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|index| list.get(index))
        else {
            w.set_recurring_status("Indica el número de un recurrente de la lista".into());
            return;
        };
        match active.delete_recurring_movement(&item.id) {
            Ok(true) => {
                w.set_recurring_delete_input("".into());
                w.set_recurring_status(
                    "Recurrente eliminado; los movimientos ya registrados se conservan".into(),
                );
                refresh_dashboard(&w, active);
                refresh_recurring(&w, active);
            }
            _ => w.set_recurring_status("No se pudo eliminar el recurrente".into()),
        }
    });
    let recurring_preview_ledger = Rc::clone(&ledger);
    let recurring_preview_state = Rc::clone(&recurring_plan);
    let weak = window.as_weak();
    window.on_preview_recurring_due(move || {
        let Some(w) = weak.upgrade() else { return };
        let active = recurring_preview_ledger.borrow();
        let Some(active) = active.as_ref() else {
            w.set_recurring_status("Desbloquea primero tu espacio local".into());
            return;
        };
        refresh_recurring(&w, active);
        let list = active.list_recurring_movements().unwrap_or_default();
        let today = parse_date(&today_iso())
            .unwrap_or_else(|_| LocalDate::new(2026, 1, 1).expect("fecha válida"));
        let plan = plan_due(&list, today, movement_id_sequence());
        let lines = plan
            .movements
            .iter()
            .take(40)
            .map(|item| {
                format!(
                    "• {} · {} · {}",
                    item.occurred_on.to_iso8601(),
                    item.description,
                    money(item.amount)
                )
            })
            .collect::<Vec<_>>();
        let more = plan.movements.len().saturating_sub(lines.len());
        let mut text = if plan.movements.is_empty() {
            "No hay movimientos vencidos.".to_string()
        } else {
            format!(
                "Vencidos a registrar: {}\n{}",
                plan.movements.len(),
                lines.join("\n")
            )
        };
        if more > 0 {
            text.push_str(&format!("\n… y {more} más"));
        }
        if plan.truncated > 0 {
            text.push_str(
                "\nHay recurrentes con muchas repeticiones atrasadas: se registrarán por tandas.",
            );
        }
        w.set_recurring_due_text(text.into());
        *recurring_preview_state.borrow_mut() = plan;
    });
    let recurring_confirm_ledger = Rc::clone(&ledger);
    let recurring_confirm_state = Rc::clone(&recurring_plan);
    let weak = window.as_weak();
    window.on_confirm_recurring_due(move || {
        let Some(w) = weak.upgrade() else { return };
        let mut active = recurring_confirm_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_recurring_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let plan = std::mem::take(&mut *recurring_confirm_state.borrow_mut());
        if plan.movements.is_empty() {
            w.set_recurring_status("No hay vencidos que registrar".into());
            return;
        }
        match apply_due(active, plan) {
            Ok(count) => {
                refresh_dashboard(&w, active);
                refresh_recurring(&w, active);
                w.set_recurring_due_text("".into());
                w.set_recurring_status(format!("Registrados {count} movimientos").into());
            }
            Err(_) => w.set_recurring_status("No se pudo guardar; no se cambió nada".into()),
        }
    });
    let recat_plan = Rc::new(RefCell::new(Vec::<Movement>::new()));
    let recat_preview_ledger = Rc::clone(&ledger);
    let recat_preview_state = Rc::clone(&recat_plan);
    let weak = window.as_weak();
    window.on_preview_recategorize(move || {
        let Some(w) = weak.upgrade() else { return };
        let active = recat_preview_ledger.borrow();
        let Some(active) = active.as_ref() else {
            w.set_recategorize_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let movements = active.list_movements().unwrap_or_default();
        let rules = active.list_category_rules().unwrap_or_default();
        let plan = plan_recategorization(&movements, &rules);
        let uncategorized = movements
            .iter()
            .filter(|item| item.category.trim().eq_ignore_ascii_case("sin categoría"))
            .count();
        let lines = plan
            .iter()
            .take(40)
            .map(|item| format!("• {} → {}", item.description, item.category))
            .collect::<Vec<_>>();
        let more = plan.len().saturating_sub(lines.len());
        let mut text = format!(
            "Sin categoría: {uncategorized} · con regla aplicable: {}\n{}",
            plan.len(),
            lines.join("\n")
        );
        if more > 0 {
            text.push_str(&format!("\n… y {more} más"));
        }
        w.set_recategorize_text(text.into());
        w.set_recategorize_status(if plan.is_empty() {
            "Ningún movimiento «sin categoría» coincide con una regla activa.".into()
        } else {
            "Vista previa lista; confirma para guardar. Las categorías que escribiste no se tocan."
                .into()
        });
        *recat_preview_state.borrow_mut() = plan;
    });
    let recat_confirm_ledger = Rc::clone(&ledger);
    let recat_confirm_state = Rc::clone(&recat_plan);
    let weak = window.as_weak();
    window.on_confirm_recategorize(move || {
        let Some(w) = weak.upgrade() else { return };
        let mut active = recat_confirm_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_recategorize_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let plan = std::mem::take(&mut *recat_confirm_state.borrow_mut());
        if plan.is_empty() {
            w.set_recategorize_status(
                "Genera una vista previa con cambios antes de confirmar".into(),
            );
            return;
        }
        match apply_recategorization(active, plan) {
            Ok(count) => {
                refresh_dashboard(&w, active);
                w.set_recategorize_text("".into());
                w.set_recategorize_status(format!("Recategorizados {count} movimientos").into());
            }
            Err(_) => w.set_recategorize_status("No se pudo guardar; no se cambió nada".into()),
        }
    });
    let backup_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_create_backup(move |passphrase| {
        let Some(w) = weak.upgrade() else { return };
        if passphrase.is_empty() {
            w.set_backup_status("Introduce la contraseña para cifrar la copia".into());
            return;
        }
        let path = backup_path();
        let Some(directory) = path.parent() else {
            w.set_backup_status("No se pudo preparar la carpeta de copias".into());
            return;
        };
        if fs::create_dir_all(directory).is_err() {
            w.set_backup_status("No se pudo preparar la carpeta de copias".into());
            return;
        }
        let active = backup_ledger.borrow();
        let Some(active) = active.as_ref() else {
            w.set_backup_status("Desbloquea primero tu espacio local".into());
            return;
        };
        match active.create_encrypted_backup(&path, &passphrase) {
            Ok(()) => {
                let filename = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("copia.db");
                w.set_backup_password_input("".into());
                w.set_backup_status(format!("Copia creada: {filename}").into());
            }
            Err(SqlCipherLedgerError::EmptyKey) => {
                w.set_backup_status("Introduce la contraseña para cifrar la copia".into())
            }
            Err(SqlCipherLedgerError::BackupAlreadyExists) => {
                w.set_backup_status("La copia ya existe; vuelve a intentarlo".into())
            }
            Err(_) => w.set_backup_status("No se pudo crear la copia cifrada".into()),
        }
    });
    let delete_ledger = Rc::clone(&ledger);
    let edit_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_edit_movement(move |number| {
        let Some(w) = weak.upgrade() else { return };
        let active = edit_ledger.borrow();
        let Some(active) = active.as_ref() else {
            return;
        };
        let Ok(position) = parse_movement_position(&number) else {
            w.set_delete_status("Indica un número de movimiento válido".into());
            return;
        };
        if let Ok(Some(movement)) = active
            .list_movements()
            .map(|items| movement_at_position(items, position))
        {
            w.set_editing_movement_id(movement.id.into());
            w.set_account_input(movement.account_id.into());
            w.set_category_input(movement.category.into());
            w.set_description_input(movement.description.into());
            w.set_amount_input(money_input(movement.amount).into());
            w.set_date_input(movement.occurred_on.to_iso8601().into());
            w.set_form_open(true);
        } else {
            w.set_delete_status("No existe un movimiento con ese número".into());
        }
    });
    let weak = window.as_weak();
    window.on_delete_movement(move |number| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = delete_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_delete_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let position = match parse_movement_position(&number) {
            Ok(position) => position,
            Err(_) => {
                w.set_delete_status("Indica un número de movimiento válido".into());
                w.set_delete_confirmation_open(false);
                return;
            }
        };
        let selected = match active.list_movements() {
            Ok(movements) => movement_at_position(movements, position),
            Err(_) => {
                w.set_delete_status("No se pudo leer el movimiento".into());
                return;
            }
        };
        let Some(selected) = selected else {
            w.set_delete_status("No existe un movimiento con ese número".into());
            w.set_delete_confirmation_open(false);
            return;
        };
        match remove_movement(active, &selected.id) {
            Ok(true) => {
                refresh_dashboard(&w, active);
                w.set_delete_confirmation_open(false);
            }
            Ok(false) | Err(_) => w.set_delete_status("No se pudo eliminar el movimiento".into()),
        }
    });
    let planning_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_save_budget(move |category, limit, year, month| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = planning_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_planning_status("Desbloquea primero tu espacio local".into());
            return;
        };
        match build_budget(&category, &limit, &year, &month) {
            Ok(budget) => match record_category_budget(active, budget) {
                Ok(()) => {
                    refresh_dashboard(&w, active);
                    w.set_budget_category_input("".into());
                    w.set_budget_limit_input("".into());
                }
                Err(_) => w.set_planning_status("No se pudo guardar el presupuesto".into()),
            },
            Err(_) => w.set_planning_status("Completa categoría y límite válido".into()),
        }
    });
    let rules_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_save_category_rule(move |pattern, category| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = rules_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_planning_status("Desbloquea primero tu espacio local".into());
            return;
        };
        match build_category_rule(&pattern, &category) {
            Ok(rule) => match record_category_rule(active, rule) {
                Ok(()) => {
                    refresh_dashboard(&w, active);
                    w.set_rule_pattern_input("".into());
                    w.set_rule_category_input("".into());
                    w.set_planning_status("Regla local guardada".into());
                }
                Err(_) => w.set_planning_status("No se pudo guardar la regla local".into()),
            },
            Err(error) => w.set_planning_status(error.into()),
        }
    });
    let rule_state_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_set_category_rule_active(move |number, active| {
        let Some(w) = weak.upgrade() else { return };
        let mut ledger = rule_state_ledger.borrow_mut();
        let Some(ledger) = ledger.as_mut() else {
            w.set_planning_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let Ok(position) = parse_movement_position(&number) else {
            w.set_planning_status("Indica un número de regla válido".into());
            return;
        };
        let Some(rule) = ledger
            .list_category_rules()
            .ok()
            .and_then(|rules| rules.into_iter().nth(position - 1))
        else {
            w.set_planning_status("No existe una regla con ese número".into());
            return;
        };
        match change_category_rule_state(ledger, &rule.id, active) {
            Ok(true) => {
                refresh_dashboard(&w, ledger);
                w.set_planning_status(if active {
                    "Regla activada".into()
                } else {
                    "Regla desactivada".into()
                });
            }
            _ => w.set_planning_status("No se pudo actualizar la regla".into()),
        }
    });
    let reconciliation_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_set_movement_reconciled(move |number, reconciled| {
        let Some(w) = weak.upgrade() else { return };
        let mut ledger = reconciliation_ledger.borrow_mut();
        let Some(ledger) = ledger.as_mut() else {
            w.set_delete_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let Ok(position) = parse_movement_position(&number) else {
            w.set_delete_status("Indica un número válido".into());
            return;
        };
        let Some(movement) = ledger
            .list_movements()
            .ok()
            .and_then(|items| movement_at_position(items, position))
        else {
            w.set_delete_status("No existe ese movimiento".into());
            return;
        };
        let result = if reconciled {
            Reconciliation::new(movement.id.clone(), movement.occurred_on)
                .map_err(|_| ())
                .and_then(|item| reconcile_movement(ledger, item).map_err(|_| ()))
        } else {
            undo_reconciliation(ledger, &movement.id)
                .map(|_| ())
                .map_err(|_| ())
        };
        if result.is_ok() {
            refresh_dashboard(&w, ledger);
            w.set_delete_status(if reconciled {
                "Movimiento conciliado".into()
            } else {
                "Conciliación deshecha".into()
            });
        } else {
            w.set_delete_status("No se pudo actualizar la conciliación".into());
        }
    });
    let goal_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_save_goal(move |name, target, saved| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = goal_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_planning_status("Desbloquea primero tu espacio local".into());
            return;
        };
        match build_savings_goal(&name, &target, &saved) {
            Ok(goal) => match record_savings_goal(active, goal) {
                Ok(()) => {
                    refresh_dashboard(&w, active);
                    w.set_goal_name_input("".into());
                    w.set_goal_target_input("".into());
                    w.set_goal_saved_input("0".into());
                }
                Err(_) => w.set_planning_status("No se pudo guardar el objetivo".into()),
            },
            Err(error) => w.set_planning_status(error.into()),
        }
    });
    let holdings_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_save_holding(move |account, name, symbol, invested, value, date| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = holdings_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_holding_status("Desbloquea primero tu espacio local".into());
            return;
        };
        match build_holding(&account, &name, &symbol, &invested, &value, &date) {
            Ok(holding) => match record_portfolio_holding(active, holding) {
                Ok(()) => {
                    refresh_dashboard(&w, active);
                    w.set_holding_name_input("".into());
                    w.set_holding_symbol_input("".into());
                    w.set_holding_invested_input("0".into());
                    w.set_holding_value_input("0".into());
                }
                Err(_) => w.set_holding_status("No se pudo guardar la posición".into()),
            },
            Err(message) => w.set_holding_status(message.into()),
        }
    });
    let offers_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_save_bank_offer(move |institution, product, fee, notes, source, date| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = offers_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_holding_status("Desbloquea primero tu espacio local".into());
            return;
        };
        match build_bank_offer(&institution, &product, &fee, &notes, &source, &date) {
            Ok(offer) => match record_bank_offer(active, offer) {
                Ok(()) => {
                    refresh_dashboard(&w, active);
                    w.set_bank_institution_input("".into());
                    w.set_bank_product_input("".into());
                    w.set_bank_fee_input("0".into());
                    w.set_bank_notes_input("".into());
                    w.set_bank_source_input("".into());
                }
                Err(_) => w.set_holding_status("No se pudo guardar la comparación".into()),
            },
            Err(message) => w.set_holding_status(message.into()),
        }
    });
    let subscription_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_save_subscription(move |frequency, name, amount, date| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = subscription_ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_subscription_status("Desbloquea primero tu espacio local".into());
            return;
        };
        match build_subscription(frequency, &name, &amount, &date) {
            Ok(subscription) => match record_subscription(active, subscription) {
                Ok(()) => {
                    refresh_dashboard(&w, active);
                    w.set_subscription_name_input("".into());
                    w.set_subscription_amount_input("".into());
                    w.set_subscription_form_open(false);
                }
                Err(_) => w.set_subscription_status("No se pudo guardar la suscripción".into()),
            },
            Err(error) => w.set_subscription_status(error.into()),
        }
    });
    let unlock_ledger = Rc::clone(&ledger);
    let weak = window.as_weak();
    window.on_unlock(move |passphrase, confirmation| {
        let Some(w) = weak.upgrade() else { return };
        if passphrase.is_empty() {
            w.set_unlock_status("Introduce una contraseña".into());
            return;
        }
        let path = database_path();
        let is_new = !path.exists();
        if is_new && passphrase != confirmation {
            w.set_unlock_status("Las contraseñas no coinciden".into());
            return;
        }
        if let Some(directory) = path.parent()
            && fs::create_dir_all(directory).is_err()
        {
            w.set_unlock_status("No se pudo preparar el directorio local".into());
            return;
        }
        match SqlCipherLedger::open(path, &passphrase) {
            Ok(opened) => {
                *unlock_ledger.borrow_mut() = Some(opened);
                if let Some(active) = unlock_ledger.borrow().as_ref() {
                    refresh_dashboard(&w, active);
                }
                w.set_unlock_input("".into());
                w.set_unlock_confirmation("".into());
                w.set_unlock_status("".into());
                w.set_is_unlocked(true);
                w.set_unlock_open(false);
            }
            Err(SqlCipherLedgerError::EmptyKey) => {
                w.set_unlock_status("Introduce una contraseña".into())
            }
            Err(_) => w.set_unlock_status(
                "No se pudo desbloquear la base. Comprueba la contraseña.".into(),
            ),
        }
    });
    let weak = window.as_weak();
    window.on_save_movement(move |kind, account, category, description, amount, date| {
        let Some(w) = weak.upgrade() else { return };
        let mut active = ledger.borrow_mut();
        let Some(active) = active.as_mut() else {
            w.set_form_status("Desbloquea primero tu espacio local".into());
            return;
        };
        let category = if category.trim().is_empty() {
            active
                .list_category_rules()
                .ok()
                .and_then(|rules| suggest_category(&rules, &description))
                .unwrap_or_else(|| category.to_string())
        } else {
            category.to_string()
        };
        let editing_id = w.get_editing_movement_id();
        match build_movement_with_id(
            &editing_id,
            kind,
            &account,
            &category,
            &description,
            &amount,
            &date,
        ) {
            Ok(movement) => match if editing_id.is_empty() {
                record_movement(active, movement)
            } else {
                revise_movement(active, movement).map(|_| ())
            } {
                Ok(()) => {
                    refresh_dashboard(&w, active);
                    w.set_category_input("".into());
                    w.set_description_input("".into());
                    w.set_amount_input("".into());
                    w.set_editing_movement_id("".into());
                    w.set_form_open(false);
                }
                Err(_) => w.set_form_status("No se pudo guardar el movimiento local".into()),
            },
            Err(error) => w.set_form_status(error.into()),
        }
    });
    Ok(window)
}

fn build_movement(
    kind: i32,
    account: &str,
    category: &str,
    description: &str,
    amount: &str,
    date: &str,
) -> Result<Movement, String> {
    let kind = if kind == 1 {
        MovementKind::Income
    } else {
        MovementKind::Expense
    };
    Movement::new(
        movement_id(),
        account.into(),
        category.into(),
        description.into(),
        kind,
        parse_amount(amount)?,
        parse_date(date)?,
    )
    .map_err(|_| "Completa categoría y descripción".into())
}

fn parse_movement_position(input: &str) -> Result<usize, ()> {
    input
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or(())
}

fn movement_at_position(movements: Vec<Movement>, position: usize) -> Option<Movement> {
    movements.into_iter().nth(position.saturating_sub(1))
}

fn build_movement_with_id(
    id: &str,
    kind: i32,
    account: &str,
    category: &str,
    description: &str,
    amount: &str,
    date: &str,
) -> Result<Movement, String> {
    let mut movement = build_movement(kind, account, category, description, amount, date)?;
    if !id.is_empty() {
        movement.id = id.into();
    }
    Ok(movement)
}

fn build_subscription(
    frequency: i32,
    name: &str,
    amount: &str,
    date: &str,
) -> Result<Subscription, String> {
    Subscription::new(
        subscription_id(),
        "general".into(),
        name.into(),
        parse_amount(amount)?,
        if frequency == 1 {
            BillingFrequency::Yearly
        } else {
            BillingFrequency::Monthly
        },
        parse_date(date)?,
    )
    .map_err(|_| "Completa el nombre de la suscripción".into())
}

fn build_budget(
    category: &str,
    limit: &str,
    year: &str,
    month: &str,
) -> Result<CategoryBudget, String> {
    CategoryBudget::new(
        budget_id(),
        category.into(),
        year.parse().map_err(|_| "Año no válido")?,
        month.parse().map_err(|_| "Mes no válido")?,
        parse_amount(limit)?,
    )
    .map_err(|_| "Completa categoría y límite válido".into())
}

fn build_savings_goal(name: &str, target: &str, saved: &str) -> Result<SavingsGoal, String> {
    SavingsGoal::new(
        goal_id(),
        name.into(),
        parse_amount(target)?,
        parse_non_negative_amount(saved)?,
    )
    .map_err(|_| "Completa nombre y cantidades válidas".into())
}

fn build_category_rule(pattern: &str, category: &str) -> Result<CategoryRule, String> {
    CategoryRule::new(
        format!("r-{}", timestamp_nanos()),
        pattern.into(),
        category.into(),
        true,
    )
    .map_err(|_| "Completa el texto y la categoría de la regla".into())
}

fn build_holding(
    account: &str,
    name: &str,
    symbol: &str,
    invested: &str,
    value: &str,
    date: &str,
) -> Result<PortfolioHolding, String> {
    PortfolioHolding::new(
        format!("p-{}", timestamp_nanos()),
        account.into(),
        name.into(),
        symbol.into(),
        parse_non_negative_amount(invested)?,
        parse_non_negative_amount(value)?,
        parse_date(date)?,
    )
    .map_err(|_| "Completa posición, importes y fecha válidos".into())
}

fn build_bank_offer(
    institution: &str,
    product: &str,
    fee: &str,
    notes: &str,
    source: &str,
    date: &str,
) -> Result<BankOffer, String> {
    BankOffer::new(
        format!("o-{}", timestamp_nanos()),
        institution.into(),
        product.into(),
        parse_non_negative_amount(fee)?,
        notes.into(),
        source.into(),
        parse_date(date)?,
    )
    .map_err(|_| "Completa datos, fecha y URL oficial https:// válidos".into())
}

fn refresh_dashboard(window: &AppWindow, ledger: &SqlCipherLedger) {
    if let Ok(Ok(summary)) = calculate_current_summary(ledger) {
        window.set_accumulated_value(money(summary.balance().unwrap_or(Money::ZERO)).into());
    }
    if let Ok(movements) = ledger.list_movements() {
        let recent = movements.first().map_or_else(
            || "Aún no hay movimientos. Añade el primero cuando estés listo.".to_owned(),
            |movement| {
                format!(
                    "Último movimiento: {} · {}",
                    movement.description,
                    money(movement.amount)
                )
            },
        );
        window.set_recent_text(if movements.is_empty() {
            recent.into()
        } else {
            format!("{} en total", movements.len()).into()
        });
        refresh_month_view(window, ledger, &movements);
        let reconciled = reconciled_ids(ledger);
        window.set_movement_rows(ModelRc::new(VecModel::from(movement_rows(
            &movements,
            &movements,
            &reconciled,
        ))));
        window.set_movement_list_text(if movements.is_empty() {
            "Todavía no hay movimientos guardados.".into()
        } else {
            format!("{} movimientos", movements.len()).into()
        });
        let mut expenses_by_category = BTreeMap::<String, Money>::new();
        for movement in &movements {
            if movement.kind == MovementKind::Expense {
                let total = expenses_by_category
                    .entry(movement.category.clone())
                    .or_insert(Money::ZERO);
                *total = total.checked_add(movement.amount).unwrap_or(*total);
            }
        }
        let analysis = expenses_by_category
            .iter()
            .map(|(category, total)| format!("{category}: {}", money(*total)))
            .collect::<Vec<_>>()
            .join("\n");
        window.set_category_analysis_text(if analysis.is_empty() {
            "Aún no hay gastos por categoría.".into()
        } else {
            analysis.into()
        });
        let beneficiaries = beneficiaries(&movements).join("\n");
        window.set_beneficiary_list_text(if beneficiaries.is_empty() {
            "Sin beneficiarios todavía.".into()
        } else {
            beneficiaries.into()
        });
        if let (Some(first), Ok(reconciliations)) =
            (movements.first(), ledger.list_reconciliations())
            && let Ok(totals) = reconciliation_totals(
                &movements,
                &reconciliations,
                &first.account_id,
                first.occurred_on.year(),
                first.occurred_on.month(),
            )
        {
            window.set_reconciliation_summary_text(
                format!(
                    "Cuenta {} · {}/{}\nConciliado: {} · Pendiente: {}",
                    first.account_id,
                    first.occurred_on.month(),
                    first.occurred_on.year(),
                    money(totals.reconciled),
                    money(totals.pending)
                )
                .into(),
            );
        }
    }
    if let Ok(subscriptions) = ledger.list_subscriptions() {
        let list = subscriptions
            .iter()
            .map(|subscription| {
                let frequency = match subscription.frequency {
                    BillingFrequency::Monthly => "Mensual",
                    BillingFrequency::Yearly => "Anual",
                };
                format!(
                    "{} · {} · {} · {}",
                    subscription.next_charge.to_iso8601(),
                    frequency,
                    subscription.name,
                    money(subscription.amount)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        window.set_subscription_rows(ModelRc::new(VecModel::from(subscription_rows(
            &subscriptions,
        ))));
        window.set_subscription_total_text(monthly_cost_text(&subscriptions).into());
        let today = LocalDate::from_iso8601(&today_iso())
            .unwrap_or_else(|_| LocalDate::new(2026, 1, 1).expect("fecha de respaldo válida"));
        let horizon = finanzas_application::insights::add_months(today, 6);
        let balance = calculate_current_summary(ledger)
            .ok()
            .and_then(Result::ok)
            .and_then(|summary| summary.balance())
            .unwrap_or(Money::ZERO);
        let recurring = ledger.list_recurring_movements().unwrap_or_default();
        let forecast = forecast_scheduled(&subscriptions, &recurring, today, horizon, balance);
        window.set_forecast_rows(ModelRc::new(VecModel::from(
            forecast
                .iter()
                .map(|item| ForecastRow {
                    date: item.date.to_iso8601().into(),
                    name: item.name.clone().into(),
                    amount: format!(
                        "{}{}",
                        if item.kind == MovementKind::Income {
                            "+"
                        } else {
                            "−"
                        },
                        money(item.amount)
                    )
                    .into(),
                    balance: money(item.balance_after).into(),
                    negative: item.balance_after.cents() < 0,
                })
                .collect::<Vec<_>>(),
        )));
        window.set_forecast_note(
            format!(
                "Estimación: parte del saldo acumulado actual ({}) y aplica solo las suscripciones y los recurrentes guardados hasta {}. No prevé otros ingresos ni gastos.",
                money(balance),
                horizon.to_iso8601()
            )
            .into(),
        );
        window.set_subscription_list_text(if list.is_empty() {
            "No hay suscripciones guardadas.".into()
        } else {
            list.into()
        });
    }
    if let Ok(budgets) = ledger.list_category_budgets() {
        let movements = ledger.list_movements().unwrap_or_default();
        let list = budgets
            .iter()
            .filter_map(|budget| {
                budget.progress(&movements).ok().map(|progress| {
                    format!(
                        "{} · {} / {}",
                        budget.category,
                        money(progress.spent),
                        money(progress.limit)
                    )
                })
            })
            .collect::<Vec<_>>()
            .join("\n");
        let rows = budgets
            .iter()
            .filter_map(|budget| {
                budget
                    .progress(&movements)
                    .ok()
                    .map(|progress| budget_row(&budget.category, progress.spent, progress.limit))
            })
            .collect::<Vec<_>>();
        window.set_budget_rows(ModelRc::new(VecModel::from(rows)));
        window.set_budget_list_text(if list.is_empty() {
            "No hay presupuestos definidos.".into()
        } else {
            list.into()
        });
    }
    if let Ok(goals) = ledger.list_savings_goals() {
        let list = goals
            .iter()
            .map(|goal| {
                format!(
                    "{} · {} / {}",
                    goal.name,
                    money(goal.saved),
                    money(goal.target)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let rows = goals
            .iter()
            .map(|goal| {
                let (ratio, percent) = ratio_and_percent(goal.saved, goal.target);
                GoalRow {
                    name: goal.name.clone().into(),
                    saved: money(goal.saved).into(),
                    target: money(goal.target).into(),
                    percent: percent.into(),
                    ratio,
                }
            })
            .collect::<Vec<_>>();
        window.set_goal_rows(ModelRc::new(VecModel::from(rows)));
        window.set_goal_list_text(if list.is_empty() {
            "No hay objetivos de ahorro definidos.".into()
        } else {
            list.into()
        });
    }
    if let Ok(holdings) = ledger.list_portfolio_holdings() {
        let list = holdings
            .iter()
            .map(|holding| {
                format!(
                    "{} · {} · {} · valor {} · resultado {}",
                    holding.account_id,
                    holding.name,
                    holding.symbol,
                    money(holding.current_value),
                    holding.result().map(money).unwrap_or_else(|| "—".into()),
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let rows = holdings
            .iter()
            .map(|holding| {
                let result = holding.result();
                HoldingRow {
                    account: holding.account_id.clone().into(),
                    name: holding.name.clone().into(),
                    symbol: holding.symbol.clone().into(),
                    invested: money(holding.invested).into(),
                    value: money(holding.current_value).into(),
                    result: result.map(money).unwrap_or_else(|| "—".into()).into(),
                    positive: result.is_none_or(|value| value.cents() >= 0),
                }
            })
            .collect::<Vec<_>>();
        let invested: i64 = holdings.iter().map(|h| h.invested.cents()).sum();
        let value: i64 = holdings.iter().map(|h| h.current_value.cents()).sum();
        window.set_holding_total_text(
            format!(
                "Total: invertido {} · valor {} · resultado {}",
                money(Money::from_cents(invested)),
                money(Money::from_cents(value)),
                money(Money::from_cents(value - invested))
            )
            .into(),
        );
        window.set_holding_rows(ModelRc::new(VecModel::from(rows)));
        window.set_holding_list_text(if list.is_empty() {
            "No hay posiciones anotadas.".into()
        } else {
            list.into()
        });
    }
    if let Ok(offers) = ledger.list_bank_offers() {
        let list = offers
            .iter()
            .map(|offer| {
                format!(
                    "{} · {} · {} / mes · consultado {}\n{}\n{}",
                    offer.institution,
                    offer.product,
                    money(offer.monthly_fee),
                    offer.checked_on.to_iso8601(),
                    offer.notes,
                    offer.official_source,
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        window.set_bank_rows(ModelRc::new(VecModel::from(
            offers
                .iter()
                .map(|offer| BankOfferRow {
                    institution: offer.institution.clone().into(),
                    product: offer.product.clone().into(),
                    fee: format!("{} / mes", money(offer.monthly_fee)).into(),
                    checked: offer.checked_on.to_iso8601().into(),
                    notes: offer.notes.clone().into(),
                    source: offer.official_source.clone().into(),
                })
                .collect::<Vec<_>>(),
        )));
        window.set_bank_list_text(if list.is_empty() {
            "No hay comparativas anotadas.".into()
        } else {
            list.into()
        });
    }
    if let Ok(rules) = ledger.list_category_rules() {
        let list = rules
            .iter()
            .enumerate()
            .map(|(index, rule)| {
                let state = if rule.active { "activa" } else { "inactiva" };
                format!(
                    "{}. Si contiene «{}» → {} ({state})",
                    index + 1,
                    rule.pattern,
                    rule.category
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        window.set_rule_list_text(if list.is_empty() {
            "No hay reglas locales definidas.".into()
        } else {
            list.into()
        });
    }
}

fn movement_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("m-{nanos}")
}

fn recurring_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("r-{nanos}")
}

/// Generador de ids únicos dentro de una pasada (nanosegundos + contador).
fn movement_id_sequence() -> impl FnMut() -> String {
    let base = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut counter = 0u64;
    move || {
        counter += 1;
        format!("m-{base}-{counter}")
    }
}

fn refresh_recurring(window: &AppWindow, ledger: &SqlCipherLedger) {
    let list = ledger.list_recurring_movements().unwrap_or_default();
    let text = if list.is_empty() {
        "No hay recurrentes guardados.".to_string()
    } else {
        list.iter()
            .enumerate()
            .map(|(index, item)| {
                let frequency = match item.frequency {
                    BillingFrequency::Monthly => "mensual",
                    BillingFrequency::Yearly => "anual",
                };
                let sign = match item.kind {
                    MovementKind::Income => "+",
                    MovementKind::Expense => "−",
                };
                format!(
                    "{}. {} · {} · {}{} · {} · próxima {}",
                    index + 1,
                    item.description,
                    item.category,
                    sign,
                    money(item.amount),
                    frequency,
                    item.next_date.to_iso8601()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    window.set_recurring_list_text(text.into());
}

fn subscription_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("s-{nanos}")
}

fn budget_id() -> String {
    format!("b-{}", timestamp_nanos())
}
fn goal_id() -> String {
    format!("g-{}", timestamp_nanos())
}
fn timestamp_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}

fn database_path() -> PathBuf {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
    } else if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(path)
    } else {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(".local/share")
    };
    let saldo_nube = base.join("saldo-nube").join("finanzas.db");
    let legacy = base.join("finanzas-con-snoopy").join("finanzas.db");
    if legacy.exists() { legacy } else { saldo_nube }
}

fn backup_path() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    database_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("backups")
        .join(format!("finanzas-backup-{nanos}.db"))
}
fn parse_amount(input: &str) -> Result<Money, String> {
    let (whole, fraction) = input.trim().split_once(',').unwrap_or((input.trim(), ""));
    let euros: i64 = whole
        .parse()
        .map_err(|_| "Usa un importe como 12,50".to_string())?;
    let cents = match fraction.len() {
        0 => 0,
        1 => {
            fraction
                .parse::<i64>()
                .map_err(|_| "Importe no válido".to_string())?
                * 10
        }
        2 => fraction
            .parse()
            .map_err(|_| "Importe no válido".to_string())?,
        _ => return Err("Máximo dos decimales".into()),
    };
    let total = euros
        .checked_mul(100)
        .and_then(|n| n.checked_add(cents))
        .ok_or("Importe demasiado grande")?;
    if total <= 0 {
        Err("El importe debe ser mayor que cero".into())
    } else {
        Ok(Money::from_cents(total))
    }
}

fn parse_non_negative_amount(input: &str) -> Result<Money, String> {
    if input.trim() == "0" || input.trim() == "0,00" {
        Ok(Money::ZERO)
    } else {
        parse_amount(input)
    }
}

fn parse_date(input: &str) -> Result<LocalDate, String> {
    let p: Vec<_> = input.split('-').collect();
    if p.len() != 3 {
        return Err("Usa la fecha AAAA-MM-DD".into());
    }
    LocalDate::new(
        p[0].parse().map_err(|_| "Fecha no válida")?,
        p[1].parse().map_err(|_| "Fecha no válida")?,
        p[2].parse().map_err(|_| "Fecha no válida")?,
    )
    .map_err(|_| "Fecha no válida".into())
}

fn money(value: Money) -> String {
    let cents = value.cents();
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{},{:02} €", group_thousands(abs / 100), abs % 100)
}

/// Agrupa los millares con punto (1.234.567), como se escribe en español.
fn group_thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

/// Importe con signo para las tablas: «+» en ingresos y «-» en gastos.
fn signed_money(movement: &Movement) -> String {
    match movement.kind {
        MovementKind::Income => format!("+{}", money(movement.amount)),
        MovementKind::Expense if movement.amount.cents() > 0 => {
            format!("-{}", money(movement.amount))
        }
        MovementKind::Expense => money(movement.amount),
    }
}

fn reconciled_ids(ledger: &SqlCipherLedger) -> HashSet<String> {
    ledger
        .list_reconciliations()
        .unwrap_or_default()
        .into_iter()
        .map(|reconciliation| reconciliation.movement_id)
        .collect()
}

/// Filas de la tabla. El número es siempre la posición en la lista completa
/// (la que usan editar, eliminar y conciliar), también cuando se filtra.
fn movement_rows(
    all: &[Movement],
    shown: &[Movement],
    reconciled: &HashSet<String>,
) -> Vec<MovementRow> {
    let positions = all
        .iter()
        .enumerate()
        .map(|(index, movement)| (movement.id.as_str(), index + 1))
        .collect::<HashMap<_, _>>();
    shown
        .iter()
        .map(|movement| MovementRow {
            number: positions.get(movement.id.as_str()).copied().unwrap_or(0) as i32,
            date: movement.occurred_on.to_iso8601().into(),
            income: movement.kind == MovementKind::Income,
            category: movement.category.clone().into(),
            description: movement.description.clone().into(),
            account: movement.account_id.clone().into(),
            amount: signed_money(movement).into(),
            reconciled: reconciled.contains(&movement.id),
            color: category_color(&movement.category),
        })
        .collect()
}

const MONTHS_ES: [&str; 12] = [
    "Enero",
    "Febrero",
    "Marzo",
    "Abril",
    "Mayo",
    "Junio",
    "Julio",
    "Agosto",
    "Septiembre",
    "Octubre",
    "Noviembre",
    "Diciembre",
];

fn month_label(year: i32, month: i32) -> String {
    let name = MONTHS_ES
        .get((month.clamp(1, 12) - 1) as usize)
        .copied()
        .unwrap_or("");
    format!("{name} {year}")
}

fn month_short(month: u8) -> String {
    MONTHS_ES
        .get(usize::from(month.clamp(1, 12)) - 1)
        .map_or_else(String::new, |name| name[..3].to_lowercase())
}

/// Texto de variación frente al mes anterior; vacío de comparación si no hay base real.
fn delta_hint(current: Money, previous: Money, previous_month: u8) -> String {
    match percent_change(current, previous) {
        Some(change) => format!(
            "{} {} % vs {}",
            if change >= 0.0 { "▲" } else { "▼" },
            change.abs().round() as i64,
            month_short(previous_month)
        ),
        None => format!("sin datos en {}", month_short(previous_month)),
    }
}

/// Rellena todo lo que depende del mes visible: indicadores, categorías y evolución.
fn refresh_month_view(window: &AppWindow, ledger: &SqlCipherLedger, movements: &[Movement]) {
    let year = window.get_view_year().clamp(1, 9999) as u16;
    let month = window.get_view_month().clamp(1, 12) as u8;
    let (today_year, today_month) = {
        let today = today_iso();
        (
            today[0..4].parse::<u16>().unwrap_or(year),
            today[5..7].parse::<u8>().unwrap_or(month),
        )
    };
    window.set_month_label(month_label(i32::from(year), i32::from(month)).into());
    window.set_viewing_current_month(year == today_year && month == today_month);
    let current = month_summary(movements, year, month);
    let (previous_year, previous_month) = shift_month(year, month, -1);
    let previous = month_summary(movements, previous_year, previous_month);
    window.set_income_value(money(current.income).into());
    window.set_expense_value(money(current.expenses).into());
    window.set_balance_value(money(current.balance()).into());
    window.set_savings_rate_value(savings_rate(current.income, current.balance()).into());
    window.set_income_hint(delta_hint(current.income, previous.income, previous_month).into());
    window.set_expense_hint(delta_hint(current.expenses, previous.expenses, previous_month).into());

    let by_category = month_expenses_by_category(movements, year, month)
        .into_iter()
        .collect::<BTreeMap<_, _>>();
    window.set_category_bars(ModelRc::new(VecModel::from(category_bars(&by_category))));

    let changes = compare_expenses(movements, (year, month), (previous_year, previous_month));
    window.set_change_note(
        format!(
            "{} frente a {}",
            month_short(month),
            month_short(previous_month)
        )
        .into(),
    );
    window.set_change_rows(ModelRc::new(VecModel::from(
        changes
            .iter()
            .map(|item| ChangeRow {
                category: item.category.clone().into(),
                current: money(item.current).into(),
                previous: money(item.previous).into(),
                change: format!(
                    "{}{}",
                    if item.change_cents >= 0 { "+" } else { "−" },
                    money(Money::from_cents(item.change_cents.saturating_abs()))
                )
                .into(),
                worse: item.change_cents > 0,
                color: category_color(&item.category),
            })
            .collect::<Vec<_>>(),
    )));
    let budgets = ledger.list_category_budgets().unwrap_or_default();
    let envelope = envelope_summary(movements, &budgets, year, month);
    window.set_envelope_text(
        format!(
            "{} {} · Ingresos {} · Asignado {}",
            MONTHS_ES[usize::from(month) - 1],
            year,
            money(envelope.income),
            money(envelope.assigned)
        )
        .into(),
    );
    window.set_envelope_over(envelope.unassigned_cents < 0);
    window.set_envelope_hint(
        if envelope.assigned.cents() == 0 {
            "Aún no has asignado presupuestos a este mes.".to_string()
        } else if envelope.unassigned_cents < 0 {
            format!(
                "Asignas {} más de lo que has ingresado este mes.",
                money(Money::from_cents(
                    envelope.unassigned_cents.saturating_abs()
                ))
            )
        } else {
            format!(
                "Te quedan {} por asignar a algún sobre.",
                money(Money::from_cents(envelope.unassigned_cents))
            )
        }
        .into(),
    );

    let series = monthly_series(movements, year, month, 6);
    let max = series
        .iter()
        .flat_map(|item| [item.income.cents(), item.expenses.cents()])
        .max()
        .unwrap_or(0)
        .max(1);
    window.set_trend_bars(ModelRc::new(VecModel::from(
        series
            .iter()
            .map(|item| TrendBar {
                label: month_short(item.month).into(),
                income: money_compact(item.income).into(),
                expense: money_compact(item.expenses).into(),
                income_ratio: (item.income.cents().max(0) as f64 / max as f64) as f32,
                expense_ratio: (item.expenses.cents().max(0) as f64 / max as f64) as f32,
                current: item.year == year && item.month == month,
            })
            .collect::<Vec<_>>(),
    )));
}

/// Importe sin céntimos ni símbolo para los pies del gráfico: «2.450».
fn money_compact(value: Money) -> String {
    group_thousands(value.cents().unsigned_abs() / 100)
}

/// Lee un extracto local como texto. Si no es UTF-8 (muchos bancos exportan en
/// Windows-1252/Latin-1) se decodifica byte a byte. Rechaza archivos enormes.
fn read_statement_file(path: &str) -> Result<String, String> {
    const MAX_BYTES: u64 = 10 * 1024 * 1024;
    let metadata = fs::metadata(path).map_err(|_| "No se pudo leer el archivo local".to_owned())?;
    if metadata.len() > MAX_BYTES {
        return Err("El archivo supera 10 MB; divídelo en partes".to_owned());
    }
    let bytes = fs::read(path).map_err(|_| "No se pudo leer el archivo local".to_owned())?;
    Ok(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => error
            .into_bytes()
            .iter()
            .map(|byte| char::from(*byte))
            .collect(),
    })
}

fn percent_text(ratio: f64) -> String {
    format!("{} %", (ratio * 100.0).round() as i64)
}

fn ratio_and_percent(part: Money, whole: Money) -> (f32, String) {
    if whole.cents() <= 0 {
        return (0.0, "—".to_owned());
    }
    let ratio = part.cents() as f64 / whole.cents() as f64;
    (ratio as f32, percent_text(ratio))
}

fn budget_row(category: &str, spent: Money, limit: Money) -> BudgetRow {
    let (ratio, percent) = ratio_and_percent(spent, limit);
    BudgetRow {
        category: category.into(),
        spent: money(spent).into(),
        limit: money(limit).into(),
        percent: percent.into(),
        ratio,
    }
}

/// Barras de gasto por categoría, de mayor a menor.
fn category_bars(expenses: &BTreeMap<String, Money>) -> Vec<CategoryBar> {
    let mut sorted = expenses.iter().collect::<Vec<_>>();
    sorted.sort_by(|a, b| b.1.cents().cmp(&a.1.cents()).then_with(|| a.0.cmp(b.0)));
    let total: i64 = sorted.iter().map(|(_, amount)| amount.cents().max(0)).sum();
    let max = sorted
        .first()
        .map_or(0, |(_, amount)| amount.cents())
        .max(1);
    sorted
        .into_iter()
        .map(|(name, amount)| CategoryBar {
            name: name.clone().into(),
            amount: money(*amount).into(),
            share: if total > 0 {
                percent_text(amount.cents().max(0) as f64 / total as f64).into()
            } else {
                "".into()
            },
            ratio: (amount.cents().max(0) as f64 / max as f64) as f32,
            color: category_color(name),
        })
        .collect()
}

/// Color estable de una categoría; paleta de tonos medios legibles en claro y oscuro.
fn category_color(name: &str) -> slint::Color {
    const PALETTE: [(u8, u8, u8); CATEGORY_PALETTE_LEN] = [
        (0x3b, 0x82, 0xf6),
        (0x14, 0xb8, 0xa6),
        (0xf9, 0x73, 0x16),
        (0xa8, 0x55, 0xf7),
        (0xec, 0x48, 0x99),
        (0x84, 0xcc, 0x16),
        (0x0e, 0xa5, 0xe9),
        (0xea, 0xb3, 0x08),
        (0x63, 0x66, 0xf1),
        (0x64, 0x74, 0x8b),
    ];
    let (r, g, b) = PALETTE[category_color_index(name)];
    slint::Color::from_rgb_u8(r, g, b)
}

fn subscription_rows(subscriptions: &[Subscription]) -> Vec<SubscriptionRow> {
    let mut sorted = subscriptions.iter().collect::<Vec<_>>();
    sorted.sort_by_key(|subscription| subscription.next_charge.to_iso8601());
    sorted
        .into_iter()
        .map(|subscription| SubscriptionRow {
            date: subscription.next_charge.to_iso8601().into(),
            frequency: match subscription.frequency {
                BillingFrequency::Monthly => "Mensual",
                BillingFrequency::Yearly => "Anual",
            }
            .into(),
            name: subscription.name.clone().into(),
            amount: money(subscription.amount).into(),
        })
        .collect()
}

/// Coste mensual equivalente: las anuales se reparten entre doce meses.
fn monthly_cost_text(subscriptions: &[Subscription]) -> String {
    if subscriptions.is_empty() {
        return String::new();
    }
    let cents: i64 = subscriptions
        .iter()
        .map(|subscription| match subscription.frequency {
            BillingFrequency::Monthly => subscription.amount.cents(),
            BillingFrequency::Yearly => (subscription.amount.cents() + 6) / 12,
        })
        .sum();
    format!(
        "Coste mensual estimado: {} (las anuales repartidas en 12 meses)",
        money(Money::from_cents(cents))
    )
}

/// Parte del ingreso que no se gasta, p. ej. «51,5 %». Sin ingresos no hay tasa.
fn savings_rate(income: Money, balance: Money) -> String {
    if income.cents() <= 0 {
        return "—".to_owned();
    }
    let rate = balance.cents() as f64 / income.cents() as f64 * 100.0;
    format!("{rate:.1} %").replace('.', ",")
}

/// Fecha de hoy (UTC) en formato AAAA-MM-DD, sin depender de ningún reloj externo.
fn today_iso() -> String {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| (elapsed.as_secs() / 86_400) as i64);
    civil_from_days(days)
}

fn civil_from_days(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

fn money_input(value: Money) -> String {
    let cents = value.cents();
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{},{:02}", abs / 100, abs % 100)
}

#[cfg(test)]
mod tests {
    use super::{
        Money, civil_from_days, delta_hint, group_thousands, money, money_compact, money_input,
        month_label, month_short, parse_amount, parse_movement_position, savings_rate,
    };

    #[test]
    fn movement_position_is_one_based_and_rejects_invalid_input() {
        assert_eq!(parse_movement_position("1"), Ok(1));
        assert_eq!(parse_movement_position(" 12 "), Ok(12));
        assert!(parse_movement_position("0").is_err());
        assert!(parse_movement_position("dos").is_err());
    }

    #[test]
    fn money_pads_cents_to_two_digits() {
        assert_eq!(money(Money::from_cents(1205)), "12,05 €");
        assert_eq!(money(Money::from_cents(1200)), "12,00 €");
        assert_eq!(money(Money::from_cents(5)), "0,05 €");
        assert_eq!(money(Money::from_cents(-50)), "-0,50 €");
        assert_eq!(money(Money::from_cents(-1205)), "-12,05 €");
    }

    #[test]
    fn money_groups_thousands_for_display_only() {
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1_000), "1.000");
        assert_eq!(group_thousands(1_234_567), "1.234.567");
        assert_eq!(money(Money::from_cents(245_000)), "2.450,00 €");
        assert_eq!(money(Money::from_cents(-123_456_789)), "-1.234.567,89 €");
        assert_eq!(money_input(Money::from_cents(245_000)), "2450,00");
    }

    #[test]
    fn savings_rate_handles_no_income_and_rounds() {
        assert_eq!(savings_rate(Money::ZERO, Money::from_cents(100)), "—");
        assert_eq!(
            savings_rate(Money::from_cents(245_000), Money::from_cents(126_255)),
            "51,5 %"
        );
        assert_eq!(
            savings_rate(Money::from_cents(1_000), Money::from_cents(-500)),
            "-50,0 %"
        );
    }

    #[test]
    fn civil_date_conversion_matches_known_days() {
        assert_eq!(civil_from_days(0), "1970-01-01");
        assert_eq!(civil_from_days(19_723), "2024-01-01");
        assert_eq!(civil_from_days(19_782), "2024-02-29");
        assert_eq!(civil_from_days(20_794), "2026-12-07");
    }

    #[test]
    fn month_names_and_deltas_are_in_spanish_and_honest() {
        assert_eq!(month_label(2026, 12), "Diciembre 2026");
        assert_eq!(month_label(2026, 1), "Enero 2026");
        assert_eq!(month_short(11), "nov");
        assert_eq!(
            delta_hint(Money::from_cents(150), Money::from_cents(100), 11),
            "▲ 50 % vs nov"
        );
        assert_eq!(
            delta_hint(Money::from_cents(50), Money::from_cents(100), 11),
            "▼ 50 % vs nov"
        );
        assert_eq!(
            delta_hint(Money::from_cents(50), Money::ZERO, 11),
            "sin datos en nov"
        );
        assert_eq!(money_compact(Money::from_cents(245_050)), "2.450");
    }

    #[test]
    fn money_input_keeps_sign_and_two_decimals() {
        assert_eq!(money_input(Money::from_cents(1205)), "12,05");
        assert_eq!(money_input(Money::from_cents(1200)), "12,00");
        assert_eq!(money_input(Money::from_cents(-50)), "-0,50");
    }

    #[test]
    fn editing_an_amount_does_not_change_it() {
        for cents in 1..=5_000 {
            let shown = money_input(Money::from_cents(cents));
            let parsed = parse_amount(&shown).expect("el importe mostrado debe poder leerse");
            assert_eq!(parsed.cents(), cents, "importe {shown}");
        }
    }
}
