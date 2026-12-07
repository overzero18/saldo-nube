//! Análisis derivados de los movimientos: resumen mensual, evolución, previsión
//! de pagos, división de un movimiento y recategorización en bloque. No guarda nada
//! por su cuenta salvo en `split_movement` y `apply_recategorization`, que usan las
//! operaciones del repositorio.

use std::collections::BTreeMap;

use finanzas_domain::{
    BillingFrequency, CategoryBudget, CategoryRule, LocalDate, Money, Movement, MovementKind,
    Subscription,
};

use crate::statements::DEFAULT_CATEGORY;
use crate::{LedgerRepository, suggest_category};

/// Ingresos y gastos de un mes natural.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MonthSummary {
    pub year: u16,
    pub month: u8,
    pub income: Money,
    pub expenses: Money,
}

impl MonthSummary {
    pub fn balance(self) -> Money {
        Money::from_cents(self.income.cents().saturating_sub(self.expenses.cents()))
    }
}

/// Desplaza un mes `delta` meses (negativo = atrás) sin salirse de 1–12.
pub fn shift_month(year: u16, month: u8, delta: i32) -> (u16, u8) {
    let index = i32::from(year) * 12 + i32::from(month) - 1 + delta;
    let index = index.max(12); // año 1 como mínimo
    ((index / 12) as u16, (index % 12 + 1) as u8)
}

pub fn month_summary(movements: &[Movement], year: u16, month: u8) -> MonthSummary {
    let mut summary = MonthSummary {
        year,
        month,
        income: Money::ZERO,
        expenses: Money::ZERO,
    };
    for movement in movements {
        if movement.occurred_on.year() != year || movement.occurred_on.month() != month {
            continue;
        }
        let target = match movement.kind {
            MovementKind::Income => &mut summary.income,
            MovementKind::Expense => &mut summary.expenses,
        };
        *target = Money::from_cents(target.cents().saturating_add(movement.amount.cents()));
    }
    summary
}

/// Gastos del mes por categoría, de mayor a menor (empates por nombre).
pub fn month_expenses_by_category(
    movements: &[Movement],
    year: u16,
    month: u8,
) -> Vec<(String, Money)> {
    let mut totals = BTreeMap::<String, i64>::new();
    for movement in movements {
        if movement.kind == MovementKind::Expense
            && movement.occurred_on.year() == year
            && movement.occurred_on.month() == month
        {
            let entry = totals.entry(movement.category.clone()).or_insert(0);
            *entry = entry.saturating_add(movement.amount.cents());
        }
    }
    let mut list = totals
        .into_iter()
        .map(|(name, cents)| (name, Money::from_cents(cents)))
        .collect::<Vec<_>>();
    list.sort_by(|a, b| b.1.cents().cmp(&a.1.cents()).then_with(|| a.0.cmp(&b.0)));
    list
}

/// Serie de `months` meses que termina en el indicado, del más antiguo al más reciente.
pub fn monthly_series(
    movements: &[Movement],
    end_year: u16,
    end_month: u8,
    months: usize,
) -> Vec<MonthSummary> {
    (0..months)
        .rev()
        .map(|back| {
            let (year, month) = shift_month(end_year, end_month, -(back as i32));
            month_summary(movements, year, month)
        })
        .collect()
}

/// Variación porcentual respecto al periodo anterior. Solo existe si el
/// anterior tiene un importe positivo: sin comparación real no se muestra nada.
pub fn percent_change(current: Money, previous: Money) -> Option<f64> {
    if previous.cents() <= 0 {
        return None;
    }
    Some((current.cents() - previous.cents()) as f64 / previous.cents() as f64 * 100.0)
}

/// Suma `months` meses a una fecha conservando el día cuando existe y, si no,
/// usando el último día del mes (31 de enero + 1 mes = 28/29 de febrero).
pub fn add_months(date: LocalDate, months: u32) -> LocalDate {
    let (year, month) = shift_month(date.year(), date.month(), months as i32);
    let mut day = date.day();
    loop {
        if let Ok(result) = LocalDate::new(year, month, day) {
            return result;
        }
        day -= 1;
    }
}

/// Un cobro previsto y el saldo estimado tras pagarlo.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForecastItem {
    pub date: LocalDate,
    pub name: String,
    pub amount: Money,
    pub balance_after: Money,
}

/// Cobros de las suscripciones entre `from` (incluida) y `until` (incluida),
/// en orden de fecha, con el saldo estimado tras cada uno. Es una estimación:
/// solo conoce las suscripciones guardadas y no prevé ingresos futuros.
pub fn forecast_subscriptions(
    subscriptions: &[Subscription],
    from: LocalDate,
    until: LocalDate,
    starting_balance: Money,
) -> Vec<ForecastItem> {
    let mut charges = Vec::<(LocalDate, &Subscription)>::new();
    for subscription in subscriptions {
        let step = match subscription.frequency {
            BillingFrequency::Monthly => 1,
            BillingFrequency::Yearly => 12,
        };
        for occurrence in 0..2_400u32 {
            let date = add_months(subscription.next_charge, occurrence * step);
            if date > until {
                break;
            }
            if date >= from {
                charges.push((date, subscription));
            }
        }
    }
    charges.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let mut balance = starting_balance.cents();
    charges
        .into_iter()
        .map(|(date, subscription)| {
            balance = balance.saturating_sub(subscription.amount.cents());
            ForecastItem {
                date,
                name: subscription.name.clone(),
                amount: subscription.amount,
                balance_after: Money::from_cents(balance),
            }
        })
        .collect()
}

#[derive(Debug, Eq, PartialEq)]
pub enum SplitError<E> {
    NotFound,
    Invalid(String),
    Storage(E),
}

/// Divide un movimiento en varios de la misma cuenta, tipo y fecha, uno por
/// categoría, cuya suma es exactamente el original. Orden pensado para no
/// perder datos: primero se guardan las partes (atómicamente) y solo después
/// se elimina el original; si algo falla antes, no cambia nada.
pub fn split_movement<R: LedgerRepository>(
    repository: &mut R,
    movement_id: &str,
    parts: &[(String, Money)],
    mut new_id: impl FnMut() -> String,
) -> Result<usize, SplitError<R::Error>> {
    if parts.len() < 2 {
        return Err(SplitError::Invalid("Indica al menos dos partes".into()));
    }
    let original = repository
        .list_movements()
        .map_err(SplitError::Storage)?
        .into_iter()
        .find(|movement| movement.id == movement_id)
        .ok_or(SplitError::NotFound)?;
    let mut total = 0i64;
    for (category, amount) in parts {
        if category.trim().is_empty() {
            return Err(SplitError::Invalid("Cada parte necesita categoría".into()));
        }
        if !amount.is_positive() {
            return Err(SplitError::Invalid(
                "Cada parte debe tener un importe mayor que cero".into(),
            ));
        }
        total = total
            .checked_add(amount.cents())
            .ok_or_else(|| SplitError::Invalid("Importe demasiado grande".into()))?;
    }
    if total != original.amount.cents() {
        return Err(SplitError::Invalid(format!(
            "Las partes suman {} céntimos y el movimiento tiene {}",
            total,
            original.amount.cents()
        )));
    }
    let count = parts.len();
    let mut created = Vec::with_capacity(count);
    for (index, (category, amount)) in parts.iter().enumerate() {
        let movement = Movement::new(
            new_id(),
            original.account_id.clone(),
            category.trim().to_owned(),
            format!("{} ({}/{})", original.description, index + 1, count),
            original.kind,
            *amount,
            original.occurred_on,
        )
        .map_err(|error| SplitError::Invalid(format!("{error:?}")))?;
        created.push(movement);
    }
    repository
        .save_movements_atomically(created)
        .map_err(SplitError::Storage)?;
    // El original ya está cubierto por las partes: se retira su conciliación y él mismo.
    repository
        .delete_reconciliation(movement_id)
        .map_err(SplitError::Storage)?;
    repository
        .delete_movement(movement_id)
        .map_err(SplitError::Storage)?;
    Ok(count)
}

/// Número de colores distintos que `category_color_index` puede devolver.
pub const CATEGORY_PALETTE_LEN: usize = 10;

/// Índice de color estable para una categoría (FNV-1a sobre el nombre en
/// minúsculas y sin espacios sobrantes). Misma categoría, mismo color siempre,
/// sin guardar nada en la base de datos.
pub fn category_color_index(category: &str) -> usize {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in category.trim().to_lowercase().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash as usize % CATEGORY_PALETTE_LEN
}

/// Cambio del gasto de una categoría entre dos meses.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CategoryChange {
    pub category: String,
    pub current: Money,
    pub previous: Money,
    /// `current - previous` en céntimos: positivo si se gastó más.
    pub change_cents: i64,
}

/// Compara el gasto por categoría del mes `current` con el mes `previous`,
/// ordenado por la mayor variación absoluta (empates por nombre).
pub fn compare_expenses(
    movements: &[Movement],
    current: (u16, u8),
    previous: (u16, u8),
) -> Vec<CategoryChange> {
    let now: BTreeMap<_, _> = month_expenses_by_category(movements, current.0, current.1)
        .into_iter()
        .collect();
    let before: BTreeMap<_, _> = month_expenses_by_category(movements, previous.0, previous.1)
        .into_iter()
        .collect();
    let mut names: Vec<&String> = now.keys().chain(before.keys()).collect();
    names.sort();
    names.dedup();
    let mut list = names
        .into_iter()
        .map(|name| {
            let current = now.get(name).copied().unwrap_or(Money::ZERO);
            let previous = before.get(name).copied().unwrap_or(Money::ZERO);
            CategoryChange {
                category: name.clone(),
                current,
                previous,
                change_cents: current.cents().saturating_sub(previous.cents()),
            }
        })
        .collect::<Vec<_>>();
    list.sort_by(|a, b| {
        b.change_cents
            .unsigned_abs()
            .cmp(&a.change_cents.unsigned_abs())
            .then_with(|| a.category.cmp(&b.category))
    });
    list
}

/// Reparto de un mes al estilo «sobres»: lo ingresado frente a lo que ya se
/// ha asignado en presupuestos por categoría.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnvelopeSummary {
    pub income: Money,
    pub assigned: Money,
    /// `income - assigned`: negativo si se asigna más de lo que se ingresa.
    pub unassigned_cents: i64,
}

pub fn envelope_summary(
    movements: &[Movement],
    budgets: &[CategoryBudget],
    year: u16,
    month: u8,
) -> EnvelopeSummary {
    let income = month_summary(movements, year, month).income;
    let assigned = budgets
        .iter()
        .filter(|budget| budget.year == year && budget.month == month)
        .fold(0i64, |sum, budget| sum.saturating_add(budget.limit.cents()));
    EnvelopeSummary {
        income,
        assigned: Money::from_cents(assigned),
        unassigned_cents: income.cents().saturating_sub(assigned),
    }
}

/// Movimientos «sin categoría» a los que una regla activa asigna categoría.
/// Devuelve copias ya recategorizadas; no guarda nada y nunca toca una categoría
/// escrita por la persona usuaria.
pub fn plan_recategorization(movements: &[Movement], rules: &[CategoryRule]) -> Vec<Movement> {
    movements
        .iter()
        .filter(|movement| {
            movement
                .category
                .trim()
                .eq_ignore_ascii_case(DEFAULT_CATEGORY)
        })
        .filter_map(|movement| {
            suggest_category(rules, &movement.description).map(|category| Movement {
                category,
                ..movement.clone()
            })
        })
        .collect()
}

/// Guarda de una vez las categorías propuestas por `plan_recategorization`.
/// Devuelve cuántos movimientos cambió; si falla alguno no se modifica ninguno.
pub fn apply_recategorization<R: LedgerRepository>(
    repository: &mut R,
    changes: Vec<Movement>,
) -> Result<usize, R::Error> {
    let count = changes.len();
    if count > 0 {
        repository.update_movements_atomically(changes)?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use finanzas_domain::{
        BillingFrequency, CategoryBudget, CategoryRule, LocalDate, Money, Movement, MovementKind,
        PortfolioHolding, Reconciliation, SavingsGoal, Subscription,
    };

    use super::*;
    use crate::LedgerRepository;

    fn date(year: u16, month: u8, day: u8) -> LocalDate {
        LocalDate::new(year, month, day).unwrap()
    }

    fn movement(id: &str, kind: MovementKind, cents: i64, when: LocalDate, cat: &str) -> Movement {
        Movement::new(
            id.into(),
            "general".into(),
            cat.into(),
            "Prueba".into(),
            kind,
            Money::from_cents(cents),
            when,
        )
        .unwrap()
    }

    fn subscription(
        name: &str,
        cents: i64,
        frequency: BillingFrequency,
        next: LocalDate,
    ) -> Subscription {
        Subscription::new(
            format!("s-{name}"),
            "general".into(),
            name.into(),
            Money::from_cents(cents),
            frequency,
            next,
        )
        .unwrap()
    }

    #[test]
    fn shift_month_crosses_year_boundaries() {
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 6, -18), (2024, 12));
        assert_eq!(shift_month(2026, 6, 0), (2026, 6));
    }

    #[test]
    fn month_summary_only_counts_the_requested_month() {
        let items = vec![
            movement(
                "1",
                MovementKind::Income,
                245_000,
                date(2026, 12, 1),
                "nómina",
            ),
            movement(
                "2",
                MovementKind::Expense,
                75_000,
                date(2026, 12, 2),
                "hogar",
            ),
            movement(
                "3",
                MovementKind::Expense,
                5_000,
                date(2026, 11, 30),
                "hogar",
            ),
            movement("4", MovementKind::Expense, 9_900, date(2025, 12, 5), "ocio"),
        ];
        let december = month_summary(&items, 2026, 12);
        assert_eq!(december.income.cents(), 245_000);
        assert_eq!(december.expenses.cents(), 75_000);
        assert_eq!(december.balance().cents(), 170_000);
        assert_eq!(month_summary(&items, 2026, 11).expenses.cents(), 5_000);
        assert_eq!(month_summary(&items, 2026, 10).income.cents(), 0);
    }

    #[test]
    fn category_totals_are_sorted_and_scoped_to_the_month() {
        let items = vec![
            movement("1", MovementKind::Expense, 1_000, date(2026, 12, 1), "ocio"),
            movement(
                "2",
                MovementKind::Expense,
                5_000,
                date(2026, 12, 2),
                "hogar",
            ),
            movement("3", MovementKind::Expense, 2_000, date(2026, 12, 3), "ocio"),
            movement(
                "4",
                MovementKind::Expense,
                9_999,
                date(2026, 11, 3),
                "viajes",
            ),
            movement(
                "5",
                MovementKind::Income,
                7_000,
                date(2026, 12, 3),
                "nómina",
            ),
        ];
        let list = month_expenses_by_category(&items, 2026, 12);
        assert_eq!(
            list.iter()
                .map(|(n, m)| (n.as_str(), m.cents()))
                .collect::<Vec<_>>(),
            vec![("hogar", 5_000), ("ocio", 3_000)]
        );
    }

    #[test]
    fn monthly_series_is_chronological_and_fills_empty_months() {
        let items = vec![movement(
            "1",
            MovementKind::Income,
            100,
            date(2026, 11, 1),
            "x",
        )];
        let series = monthly_series(&items, 2026, 12, 3);
        assert_eq!(
            series.iter().map(|s| (s.year, s.month)).collect::<Vec<_>>(),
            vec![(2026, 10), (2026, 11), (2026, 12)]
        );
        assert_eq!(series[1].income.cents(), 100);
        assert_eq!(series[2].income.cents(), 0);
    }

    #[test]
    fn percent_change_needs_a_real_previous_period() {
        assert_eq!(
            percent_change(Money::from_cents(150), Money::from_cents(100)),
            Some(50.0)
        );
        assert_eq!(
            percent_change(Money::from_cents(50), Money::from_cents(100)),
            Some(-50.0)
        );
        assert_eq!(percent_change(Money::from_cents(50), Money::ZERO), None);
    }

    #[test]
    fn add_months_clamps_to_the_end_of_short_months() {
        assert_eq!(add_months(date(2026, 1, 31), 1), date(2026, 2, 28));
        assert_eq!(add_months(date(2024, 1, 31), 1), date(2024, 2, 29));
        assert_eq!(add_months(date(2026, 11, 15), 3), date(2027, 2, 15));
        assert_eq!(add_months(date(2026, 3, 31), 12), date(2027, 3, 31));
    }

    #[test]
    fn forecast_orders_charges_and_keeps_the_original_day() {
        let subs = vec![
            subscription("Música", 999, BillingFrequency::Monthly, date(2026, 12, 31)),
            subscription(
                "Seguro",
                18_000,
                BillingFrequency::Yearly,
                date(2027, 2, 10),
            ),
        ];
        let forecast = forecast_subscriptions(
            &subs,
            date(2026, 12, 7),
            date(2027, 3, 31),
            Money::from_cents(100_000),
        );
        let dates = forecast
            .iter()
            .map(|i| i.date.to_iso8601())
            .collect::<Vec<_>>();
        assert_eq!(
            dates,
            vec![
                "2026-12-31",
                "2027-01-31",
                "2027-02-10",
                "2027-02-28",
                "2027-03-31"
            ]
        );
        assert_eq!(forecast[0].balance_after.cents(), 99_001);
        assert_eq!(
            forecast.last().unwrap().balance_after.cents(),
            100_000 - 4 * 999 - 18_000
        );
    }

    #[test]
    fn forecast_skips_charges_before_the_start_and_handles_empty_input() {
        let subs = vec![subscription(
            "Vieja",
            500,
            BillingFrequency::Monthly,
            date(2026, 9, 5),
        )];
        let forecast =
            forecast_subscriptions(&subs, date(2026, 12, 7), date(2027, 1, 31), Money::ZERO);
        assert_eq!(
            forecast
                .iter()
                .map(|i| i.date.to_iso8601())
                .collect::<Vec<_>>(),
            vec!["2027-01-05"]
        );
        assert!(
            forecast_subscriptions(&[], date(2026, 1, 1), date(2027, 1, 1), Money::ZERO).is_empty()
        );
    }

    #[derive(Default)]
    struct Memory {
        movements: RefCell<Vec<Movement>>,
        fail_atomic: bool,
        reconciliations_deleted: RefCell<Vec<String>>,
    }

    impl LedgerRepository for Memory {
        type Error = &'static str;
        fn save_movement(&mut self, movement: Movement) -> Result<(), Self::Error> {
            self.movements.borrow_mut().push(movement);
            Ok(())
        }
        fn save_movements_atomically(
            &mut self,
            movements: Vec<Movement>,
        ) -> Result<(), Self::Error> {
            if self.fail_atomic {
                return Err("fallo simulado");
            }
            self.movements.borrow_mut().extend(movements);
            Ok(())
        }
        fn update_movements_atomically(
            &mut self,
            movements: Vec<Movement>,
        ) -> Result<(), Self::Error> {
            if self.fail_atomic {
                return Err("fallo simulado");
            }
            let mut list = self.movements.borrow_mut();
            if movements
                .iter()
                .any(|item| !list.iter().any(|existing| existing.id == item.id))
            {
                return Err("movimiento inexistente");
            }
            for item in movements {
                if let Some(existing) = list.iter_mut().find(|existing| existing.id == item.id) {
                    *existing = item;
                }
            }
            Ok(())
        }
        fn list_movements(&self) -> Result<Vec<Movement>, Self::Error> {
            Ok(self.movements.borrow().clone())
        }
        fn delete_movement(&mut self, movement_id: &str) -> Result<bool, Self::Error> {
            let mut list = self.movements.borrow_mut();
            let before = list.len();
            list.retain(|m| m.id != movement_id);
            Ok(list.len() != before)
        }
        fn update_movement(&mut self, _: Movement) -> Result<bool, Self::Error> {
            Ok(false)
        }
        fn save_recurring_movement(
            &mut self,
            _: finanzas_domain::RecurringMovement,
        ) -> Result<(), Self::Error> {
            Ok(())
        }
        fn list_recurring_movements(
            &self,
        ) -> Result<Vec<finanzas_domain::RecurringMovement>, Self::Error> {
            Ok(vec![])
        }
        fn delete_recurring_movement(&mut self, _: &str) -> Result<bool, Self::Error> {
            Ok(false)
        }
        fn apply_recurring_atomically(
            &mut self,
            _: Vec<Movement>,
            _: Vec<finanzas_domain::RecurringMovement>,
        ) -> Result<(), Self::Error> {
            Ok(())
        }
        fn save_subscription(&mut self, _: Subscription) -> Result<(), Self::Error> {
            Ok(())
        }
        fn list_subscriptions(&self) -> Result<Vec<Subscription>, Self::Error> {
            Ok(vec![])
        }
        fn save_category_budget(&mut self, _: CategoryBudget) -> Result<(), Self::Error> {
            Ok(())
        }
        fn list_category_budgets(&self) -> Result<Vec<CategoryBudget>, Self::Error> {
            Ok(vec![])
        }
        fn save_savings_goal(&mut self, _: SavingsGoal) -> Result<(), Self::Error> {
            Ok(())
        }
        fn list_savings_goals(&self) -> Result<Vec<SavingsGoal>, Self::Error> {
            Ok(vec![])
        }
        fn save_portfolio_holding(&mut self, _: PortfolioHolding) -> Result<(), Self::Error> {
            Ok(())
        }
        fn list_portfolio_holdings(&self) -> Result<Vec<PortfolioHolding>, Self::Error> {
            Ok(vec![])
        }
        fn save_bank_offer(&mut self, _: finanzas_domain::BankOffer) -> Result<(), Self::Error> {
            Ok(())
        }
        fn list_bank_offers(&self) -> Result<Vec<finanzas_domain::BankOffer>, Self::Error> {
            Ok(vec![])
        }
        fn save_category_rule(&mut self, _: CategoryRule) -> Result<(), Self::Error> {
            Ok(())
        }
        fn list_category_rules(&self) -> Result<Vec<CategoryRule>, Self::Error> {
            Ok(vec![])
        }
        fn set_category_rule_active(&mut self, _: &str, _: bool) -> Result<bool, Self::Error> {
            Ok(false)
        }
        fn save_reconciliation(&mut self, _: Reconciliation) -> Result<(), Self::Error> {
            Ok(())
        }
        fn delete_reconciliation(&mut self, id: &str) -> Result<bool, Self::Error> {
            self.reconciliations_deleted.borrow_mut().push(id.into());
            Ok(true)
        }
        fn list_reconciliations(&self) -> Result<Vec<Reconciliation>, Self::Error> {
            Ok(vec![])
        }
    }

    fn parts(items: &[(&str, i64)]) -> Vec<(String, Money)> {
        items
            .iter()
            .map(|(c, a)| ((*c).to_owned(), Money::from_cents(*a)))
            .collect()
    }

    fn counter() -> impl FnMut() -> String {
        let mut next = 0;
        move || {
            next += 1;
            format!("parte-{next}")
        }
    }

    #[test]
    fn split_replaces_the_original_with_parts_that_add_up() {
        let mut repo = Memory::default();
        repo.movements.borrow_mut().push(movement(
            "m1",
            MovementKind::Expense,
            10_000,
            date(2026, 12, 3),
            "compra",
        ));
        let count = split_movement(
            &mut repo,
            "m1",
            &parts(&[("alimentación", 6_000), ("hogar", 4_000)]),
            counter(),
        )
        .unwrap();
        assert_eq!(count, 2);
        let list = repo.list_movements().unwrap();
        assert_eq!(list.len(), 2);
        assert!(
            list.iter()
                .all(|m| m.id != "m1" && m.occurred_on == date(2026, 12, 3))
        );
        assert_eq!(list.iter().map(|m| m.amount.cents()).sum::<i64>(), 10_000);
        assert_eq!(list[0].description, "Prueba (1/2)");
        assert_eq!(repo.reconciliations_deleted.borrow().as_slice(), ["m1"]);
    }

    #[test]
    fn split_rejects_bad_input_without_touching_data() {
        let mut repo = Memory::default();
        repo.movements.borrow_mut().push(movement(
            "m1",
            MovementKind::Expense,
            10_000,
            date(2026, 12, 3),
            "compra",
        ));
        for bad in [
            parts(&[("a", 10_000)]),
            parts(&[("a", 6_000), ("b", 3_000)]),
            parts(&[("a", 6_000), ("", 4_000)]),
            parts(&[("a", 10_000), ("b", 0)]),
        ] {
            assert!(matches!(
                split_movement(&mut repo, "m1", &bad, counter()),
                Err(SplitError::Invalid(_))
            ));
        }
        assert_eq!(
            split_movement(&mut repo, "nada", &parts(&[("a", 1), ("b", 1)]), counter()),
            Err(SplitError::NotFound)
        );
        assert_eq!(repo.list_movements().unwrap().len(), 1);
    }

    #[test]
    fn split_keeps_the_original_if_saving_the_parts_fails() {
        let mut repo = Memory {
            fail_atomic: true,
            ..Memory::default()
        };
        repo.movements.borrow_mut().push(movement(
            "m1",
            MovementKind::Expense,
            10_000,
            date(2026, 12, 3),
            "compra",
        ));
        let result = split_movement(
            &mut repo,
            "m1",
            &parts(&[("a", 4_000), ("b", 6_000)]),
            counter(),
        );
        assert_eq!(result, Err(SplitError::Storage("fallo simulado")));
        let list = repo.list_movements().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "m1");
        assert!(repo.reconciliations_deleted.borrow().is_empty());
    }

    fn described(id: &str, description: &str, category: &str) -> Movement {
        Movement::new(
            id.into(),
            "general".into(),
            category.into(),
            description.into(),
            MovementKind::Expense,
            Money::from_cents(500),
            date(2026, 12, 1),
        )
        .unwrap()
    }

    fn rule(pattern: &str, category: &str, active: bool) -> CategoryRule {
        CategoryRule::new(
            format!("r-{pattern}"),
            pattern.into(),
            category.into(),
            active,
        )
        .unwrap()
    }

    #[test]
    fn recategorization_only_touches_uncategorized_movements_with_a_matching_active_rule() {
        let movements = vec![
            described("a", "CAFÉ del centro", "sin categoría"),
            described("b", "Café con amigos", "ocio"),
            described("c", "Gasolinera", "Sin Categoría"),
            described("d", "Panadería", "sin categoría"),
        ];
        let rules = vec![
            rule("café", "restauración", true),
            rule("gasolin", "transporte", true),
            rule("panadería", "alimentación", false),
        ];
        let plan = plan_recategorization(&movements, &rules);
        assert_eq!(
            plan.iter()
                .map(|m| (m.id.as_str(), m.category.as_str()))
                .collect::<Vec<_>>(),
            vec![("a", "restauración"), ("c", "transporte")]
        );
        assert_eq!(plan[0].description, movements[0].description);
        assert!(plan_recategorization(&movements, &[]).is_empty());
    }

    #[test]
    fn applying_recategorization_updates_all_or_nothing() {
        let mut repo = Memory::default();
        repo.movements.borrow_mut().extend([
            described("a", "café", "sin categoría"),
            described("b", "café", "ocio"),
        ]);
        let plan = plan_recategorization(
            &repo.list_movements().unwrap(),
            &[rule("café", "bar", true)],
        );
        assert_eq!(apply_recategorization(&mut repo, plan), Ok(1));
        let list = repo.list_movements().unwrap();
        assert_eq!(
            (list[0].category.as_str(), list[1].category.as_str()),
            ("bar", "ocio")
        );
        assert_eq!(apply_recategorization(&mut repo, Vec::new()), Ok(0));

        let missing = vec![
            described("a", "café", "otra"),
            described("zz", "café", "otra"),
        ];
        assert_eq!(
            apply_recategorization(&mut repo, missing),
            Err("movimiento inexistente")
        );
        assert_eq!(repo.list_movements().unwrap()[0].category, "bar");
    }

    #[test]
    fn category_colors_are_stable_and_ignore_case_and_spaces() {
        assert_eq!(
            category_color_index("Comida"),
            category_color_index("  comida ")
        );
        assert!(category_color_index("transporte") < CATEGORY_PALETTE_LEN);
        let distinct: std::collections::BTreeSet<_> = [
            "comida", "ocio", "hogar", "salud", "ropa", "viajes", "coche",
        ]
        .iter()
        .map(|name| category_color_index(name))
        .collect();
        assert!(distinct.len() >= 4, "los colores deberían repartirse");
    }

    #[test]
    fn compare_expenses_orders_by_largest_change_and_includes_new_and_gone_categories() {
        let movements = vec![
            movement(
                "a",
                MovementKind::Expense,
                10_000,
                date(2026, 11, 3),
                "comida",
            ),
            movement(
                "b",
                MovementKind::Expense,
                15_000,
                date(2026, 12, 3),
                "comida",
            ),
            movement(
                "c",
                MovementKind::Expense,
                4_000,
                date(2026, 11, 9),
                "gimnasio",
            ),
            movement(
                "d",
                MovementKind::Expense,
                20_000,
                date(2026, 12, 9),
                "ocio",
            ),
            movement(
                "e",
                MovementKind::Income,
                99_000,
                date(2026, 12, 1),
                "nómina",
            ),
        ];
        let changes = compare_expenses(&movements, (2026, 12), (2026, 11));
        let summary: Vec<_> = changes
            .iter()
            .map(|c| (c.category.as_str(), c.change_cents))
            .collect();
        assert_eq!(
            summary,
            vec![("ocio", 20_000), ("comida", 5_000), ("gimnasio", -4_000)]
        );
        assert!(compare_expenses(&[], (2026, 12), (2026, 11)).is_empty());
    }

    #[test]
    fn envelope_summary_counts_only_budgets_of_that_month() {
        let movements = vec![
            movement(
                "n",
                MovementKind::Income,
                200_000,
                date(2026, 12, 1),
                "nómina",
            ),
            movement(
                "v",
                MovementKind::Income,
                50_000,
                date(2026, 11, 1),
                "nómina",
            ),
        ];
        let budget = |id: &str, month: u8, cents: i64| {
            CategoryBudget::new(
                id.into(),
                "comida".into(),
                2026,
                month,
                Money::from_cents(cents),
            )
            .unwrap()
        };
        let budgets = vec![
            budget("b1", 12, 120_000),
            budget("b2", 12, 30_000),
            budget("b3", 11, 999_999),
        ];
        let summary = envelope_summary(&movements, &budgets, 2026, 12);
        assert_eq!(summary.income.cents(), 200_000);
        assert_eq!(summary.assigned.cents(), 150_000);
        assert_eq!(summary.unassigned_cents, 50_000);
        let over = envelope_summary(&movements, &budgets, 2026, 11);
        assert_eq!(over.unassigned_cents, 50_000 - 999_999);
    }
}
