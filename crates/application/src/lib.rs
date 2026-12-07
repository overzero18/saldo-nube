//! Casos de uso. Esta capa depende del dominio, nunca de la interfaz gráfica.

pub mod insights;
pub mod recurring;
pub mod statements;

use finanzas_domain::{
    BankOffer, BudgetSummary, CategoryBudget, CategoryRule, LocalDate, Money, Movement,
    MovementKind, PortfolioHolding, Reconciliation, RecurringMovement, SavingsGoal, Subscription,
};

pub trait LedgerRepository {
    type Error;

    fn save_movement(&mut self, movement: Movement) -> Result<(), Self::Error>;
    fn save_movements_atomically(&mut self, movements: Vec<Movement>) -> Result<(), Self::Error>;
    fn list_movements(&self) -> Result<Vec<Movement>, Self::Error>;
    fn delete_movement(&mut self, movement_id: &str) -> Result<bool, Self::Error>;
    fn update_movement(&mut self, movement: Movement) -> Result<bool, Self::Error>;
    /// Actualiza varios movimientos existentes en una sola transacción: o se aplican todos o ninguno.
    fn update_movements_atomically(&mut self, movements: Vec<Movement>) -> Result<(), Self::Error>;
    fn save_subscription(&mut self, subscription: Subscription) -> Result<(), Self::Error>;
    fn save_recurring_movement(&mut self, recurring: RecurringMovement) -> Result<(), Self::Error>;
    fn list_recurring_movements(&self) -> Result<Vec<RecurringMovement>, Self::Error>;
    fn delete_recurring_movement(&mut self, recurring_id: &str) -> Result<bool, Self::Error>;
    /// Guarda los movimientos generados y adelanta la próxima fecha de cada
    /// recurrente en una sola transacción: o se aplica todo o nada.
    fn apply_recurring_atomically(
        &mut self,
        movements: Vec<Movement>,
        advanced: Vec<RecurringMovement>,
    ) -> Result<(), Self::Error>;
    fn list_subscriptions(&self) -> Result<Vec<Subscription>, Self::Error>;
    fn save_category_budget(&mut self, budget: CategoryBudget) -> Result<(), Self::Error>;
    fn list_category_budgets(&self) -> Result<Vec<CategoryBudget>, Self::Error>;
    fn save_savings_goal(&mut self, goal: SavingsGoal) -> Result<(), Self::Error>;
    fn list_savings_goals(&self) -> Result<Vec<SavingsGoal>, Self::Error>;
    fn save_portfolio_holding(&mut self, holding: PortfolioHolding) -> Result<(), Self::Error>;
    fn list_portfolio_holdings(&self) -> Result<Vec<PortfolioHolding>, Self::Error>;
    fn save_bank_offer(&mut self, offer: BankOffer) -> Result<(), Self::Error>;
    fn list_bank_offers(&self) -> Result<Vec<BankOffer>, Self::Error>;
    fn save_category_rule(&mut self, rule: CategoryRule) -> Result<(), Self::Error>;
    fn list_category_rules(&self) -> Result<Vec<CategoryRule>, Self::Error>;
    fn set_category_rule_active(
        &mut self,
        rule_id: &str,
        active: bool,
    ) -> Result<bool, Self::Error>;
    fn save_reconciliation(&mut self, reconciliation: Reconciliation) -> Result<(), Self::Error>;
    fn delete_reconciliation(&mut self, movement_id: &str) -> Result<bool, Self::Error>;
    fn list_reconciliations(&self) -> Result<Vec<Reconciliation>, Self::Error>;
}

pub fn record_movement<R: LedgerRepository>(
    repository: &mut R,
    movement: Movement,
) -> Result<(), R::Error> {
    repository.save_movement(movement)
}

pub fn record_subscription<R: LedgerRepository>(
    repository: &mut R,
    subscription: Subscription,
) -> Result<(), R::Error> {
    repository.save_subscription(subscription)
}

pub fn record_category_budget<R: LedgerRepository>(
    repository: &mut R,
    budget: CategoryBudget,
) -> Result<(), R::Error> {
    repository.save_category_budget(budget)
}

pub fn record_savings_goal<R: LedgerRepository>(
    repository: &mut R,
    goal: SavingsGoal,
) -> Result<(), R::Error> {
    repository.save_savings_goal(goal)
}

pub fn record_portfolio_holding<R: LedgerRepository>(
    repository: &mut R,
    holding: PortfolioHolding,
) -> Result<(), R::Error> {
    repository.save_portfolio_holding(holding)
}

pub fn record_bank_offer<R: LedgerRepository>(
    repository: &mut R,
    offer: BankOffer,
) -> Result<(), R::Error> {
    repository.save_bank_offer(offer)
}

pub fn record_category_rule<R: LedgerRepository>(
    repository: &mut R,
    rule: CategoryRule,
) -> Result<(), R::Error> {
    repository.save_category_rule(rule)
}

pub fn change_category_rule_state<R: LedgerRepository>(
    repository: &mut R,
    rule_id: &str,
    active: bool,
) -> Result<bool, R::Error> {
    repository.set_category_rule_active(rule_id, active)
}

pub fn reconcile_movement<R: LedgerRepository>(
    repository: &mut R,
    reconciliation: Reconciliation,
) -> Result<(), R::Error> {
    repository.save_reconciliation(reconciliation)
}

pub fn undo_reconciliation<R: LedgerRepository>(
    repository: &mut R,
    movement_id: &str,
) -> Result<bool, R::Error> {
    repository.delete_reconciliation(movement_id)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReconciliationTotals {
    pub reconciled: Money,
    pub pending: Money,
}

pub fn reconciliation_totals(
    movements: &[Movement],
    reconciliations: &[Reconciliation],
    account: &str,
    year: u16,
    month: u8,
) -> Result<ReconciliationTotals, finanzas_domain::DomainError> {
    let ids = reconciliations
        .iter()
        .map(|item| item.movement_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    movements
        .iter()
        .filter(|item| {
            item.account_id == account
                && item.occurred_on.year() == year
                && item.occurred_on.month() == month
        })
        .try_fold(ReconciliationTotals::default(), |mut totals, item| {
            let target = if ids.contains(item.id.as_str()) {
                &mut totals.reconciled
            } else {
                &mut totals.pending
            };
            *target = target
                .checked_add(item.amount)
                .ok_or(finanzas_domain::DomainError::ArithmeticOverflow)?;
            Ok(totals)
        })
}

/// Filtro local y sin efectos: opera únicamente sobre movimientos ya desbloqueados.
pub fn filter_movements(
    movements: &[Movement],
    text: &str,
    account: &str,
    category: &str,
) -> Vec<Movement> {
    let text = text.trim().to_lowercase();
    let account = account.trim();
    let category = category.trim();
    movements
        .iter()
        .filter(|item| {
            (text.is_empty() || item.description.to_lowercase().contains(&text))
                && (account.is_empty() || item.account_id == account)
                && (category.is_empty() || item.category == category)
        })
        .cloned()
        .collect()
}

pub fn filter_movements_advanced(
    movements: &[Movement],
    text: &str,
    account: &str,
    category: &str,
    kind: Option<MovementKind>,
    year: Option<u16>,
    month: Option<u8>,
) -> Vec<Movement> {
    filter_movements(movements, text, account, category)
        .into_iter()
        .filter(|item| {
            kind.is_none_or(|value| item.kind == value)
                && year.is_none_or(|value| item.occurred_on.year() == value)
                && month.is_none_or(|value| item.occurred_on.month() == value)
        })
        .collect()
}

pub fn beneficiaries(movements: &[Movement]) -> Vec<String> {
    let mut values = movements
        .iter()
        .map(|item| item.description.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect::<Vec<_>>();
    values.sort();
    values.dedup();
    values
}

pub fn export_movements_csv(movements: &[Movement]) -> String {
    let mut output = String::from("fecha,descripción,importe,tipo,categoría,cuenta\n");
    for item in movements {
        let kind = match item.kind {
            MovementKind::Income => "ingreso",
            MovementKind::Expense => "gasto",
        };
        let value = format!(
            "{}.{:02}",
            item.amount.cents() / 100,
            item.amount.cents() % 100
        );
        output.push_str(&format!(
            "{},{},{},{},{},{}\n",
            item.occurred_on.to_iso8601(),
            csv_escape(&item.description),
            value,
            kind,
            csv_escape(&item.category),
            csv_escape(&item.account_id)
        ));
    }
    output
}

fn csv_escape(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

/// Devuelve la primera regla activa que coincide. La persona usuaria decide si acepta la propuesta.
pub fn suggest_category(rules: &[CategoryRule], description: &str) -> Option<String> {
    rules
        .iter()
        .find(|rule| rule.matches(description))
        .map(|rule| rule.category.clone())
}

#[derive(Clone, Debug)]
pub struct CsvPreview {
    pub movements: Vec<Movement>,
    pub duplicates: usize,
    pub errors: Vec<String>,
    pub suggestions: Vec<String>,
}

/// Analiza CSV local antes de escribir. Cabecera: fecha,descripción,importe,tipo,categoría,cuenta.
pub fn preview_csv(csv: &str, existing: &[Movement], rules: &[CategoryRule]) -> CsvPreview {
    let mut preview = CsvPreview {
        movements: Vec::new(),
        duplicates: 0,
        errors: Vec::new(),
        suggestions: Vec::new(),
    };
    for (line_number, line) in csv.lines().enumerate().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let cells = split_csv_line(line);
        if cells.len() != 6 {
            preview.errors.push(format!(
                "Línea {}: se esperaban 6 columnas",
                line_number + 1
            ));
            continue;
        }
        let kind = match cells[3].trim().to_lowercase().as_str() {
            "gasto" | "expense" => MovementKind::Expense,
            "ingreso" | "income" => MovementKind::Income,
            _ => {
                preview.errors.push(format!(
                    "Línea {}: tipo debe ser gasto o ingreso",
                    line_number + 1
                ));
                continue;
            }
        };
        let date = match LocalDate::from_iso8601(&cells[0]) {
            Ok(value) => value,
            Err(_) => {
                preview
                    .errors
                    .push(format!("Línea {}: fecha inválida", line_number + 1));
                continue;
            }
        };
        let amount = match Money::from_decimal(&cells[2]) {
            Ok(value) if value.is_positive() => value,
            _ => {
                preview
                    .errors
                    .push(format!("Línea {}: importe inválido", line_number + 1));
                continue;
            }
        };
        let category = if cells[4].trim().is_empty() {
            let suggestion = suggest_category(rules, &cells[1]);
            if let Some(category) = &suggestion {
                preview.suggestions.push(format!(
                    "Línea {}: «{}» → categoría «{}»",
                    line_number + 1,
                    cells[1].trim(),
                    category
                ));
            }
            suggestion.unwrap_or_default()
        } else {
            cells[4].trim().to_owned()
        };
        let movement = match Movement::new(
            format!("import-{}", line_number + 1),
            cells[5].trim().to_owned(),
            category,
            cells[1].trim().to_owned(),
            kind,
            amount,
            date,
        ) {
            Ok(value) => value,
            Err(_) => {
                preview.errors.push(format!(
                    "Línea {}: faltan campos obligatorios",
                    line_number + 1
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

fn split_csv_line(line: &str) -> Vec<String> {
    let delimiter = if line.matches(';').count() > line.matches(',').count() {
        ';'
    } else {
        ','
    };
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for character in line.chars() {
        match character {
            '"' => quoted = !quoted,
            value if value == delimiter && !quoted => {
                cells.push(current.trim().to_owned());
                current.clear();
            }
            value => current.push(value),
        }
    }
    cells.push(current.trim().to_owned());
    cells
}

/// Elimina solo el movimiento solicitado. La interfaz debe pedir confirmación antes de llamarlo.
pub fn remove_movement<R: LedgerRepository>(
    repository: &mut R,
    movement_id: &str,
) -> Result<bool, R::Error> {
    repository.delete_movement(movement_id)
}

pub fn revise_movement<R: LedgerRepository>(
    repository: &mut R,
    movement: Movement,
) -> Result<bool, R::Error> {
    repository.update_movement(movement)
}

pub fn calculate_balance(income: Money, expenses: Money) -> Option<Money> {
    BudgetSummary { income, expenses }.balance()
}

pub fn calculate_current_summary<R: LedgerRepository>(
    repository: &R,
) -> Result<Result<BudgetSummary, finanzas_domain::DomainError>, R::Error> {
    repository
        .list_movements()
        .map(|movements| BudgetSummary::from_movements(&movements))
}

#[cfg(test)]
mod tests {
    use finanzas_domain::{CategoryRule, LocalDate, Money, Movement, MovementKind, Reconciliation};

    use super::{
        export_movements_csv, filter_movements_advanced, reconciliation_totals, suggest_category,
    };

    fn movement(id: &str, kind: MovementKind, month: u8) -> Movement {
        Movement::new(
            id.into(),
            "general".into(),
            "hogar".into(),
            "Luz".into(),
            kind,
            Money::from_cents(1_250),
            LocalDate::new(2026, month, 1).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn first_matching_active_rule_is_suggested() {
        let rules = vec![
            CategoryRule::new("r-1".into(), "café".into(), "ocio".into(), false).unwrap(),
            CategoryRule::new(
                "r-2".into(),
                "supermercado".into(),
                "alimentación".into(),
                true,
            )
            .unwrap(),
        ];
        assert_eq!(
            suggest_category(&rules, "COMPRA EN SUPERMERCADO"),
            Some("alimentación".into())
        );
    }

    #[test]
    fn csv_preview_rejects_bad_rows_and_omits_duplicates() {
        let csv = "fecha,descripción,importe,tipo,categoría,cuenta\n2026-10-01,Panadería,3.50,gasto,,general\n2026-10-01,Panadería,3.50,gasto,,general\nfecha-mala,Otro,2,gasto,hogar,general";
        let rules = vec![
            CategoryRule::new("r".into(), "panadería".into(), "alimentación".into(), true).unwrap(),
        ];
        let preview = super::preview_csv(csv, &[], &rules);
        assert_eq!(preview.movements.len(), 1);
        assert_eq!(preview.movements[0].category, "alimentación");
        assert_eq!(preview.duplicates, 1);
        assert_eq!(preview.errors.len(), 1);
        assert_eq!(preview.suggestions.len(), 2);
    }

    #[test]
    fn filters_and_reports_respect_type_and_period() {
        let expense = movement("e", MovementKind::Expense, 10);
        let income = movement("i", MovementKind::Income, 10);
        let other = movement("o", MovementKind::Expense, 11);
        let found = filter_movements_advanced(
            &[expense.clone(), income.clone(), other],
            "luz",
            "general",
            "hogar",
            Some(MovementKind::Expense),
            Some(2026),
            Some(10),
        );
        assert_eq!(found, vec![expense.clone()]);
        let totals = reconciliation_totals(
            &[expense.clone(), income],
            &[Reconciliation::new("e".into(), LocalDate::new(2026, 10, 2).unwrap()).unwrap()],
            "general",
            2026,
            10,
        )
        .unwrap();
        assert_eq!(totals.reconciled, Money::from_cents(1_250));
        assert_eq!(totals.pending, Money::from_cents(1_250));
    }

    #[test]
    fn export_quotes_fields_and_keeps_exact_cents() {
        let mut item = movement("e", MovementKind::Expense, 10);
        item.description = "Luz, \"octubre\"".into();
        let csv = export_movements_csv(&[item]);
        assert!(csv.contains("\"Luz, \"\"octubre\"\"\""));
        assert!(csv.contains("12.50"));
    }

    #[test]
    fn filters_and_empty_period_are_safe() {
        let item = movement("e", MovementKind::Expense, 10);
        assert!(
            filter_movements_advanced(&[item], "no coincide", "", "", None, Some(2026), Some(10))
                .is_empty()
        );
        let totals = reconciliation_totals(&[], &[], "general", 2026, 12).unwrap();
        assert_eq!(totals.reconciled, Money::ZERO);
        assert_eq!(totals.pending, Money::ZERO);
    }
}
