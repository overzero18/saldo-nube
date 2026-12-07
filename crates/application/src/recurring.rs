//! Movimientos recurrentes: cálculo de los vencidos y de la previsión. Nada se
//! registra sin confirmación y no hay procesos en segundo plano: los vencidos se
//! generan cuando la persona usuaria lo pide.

use finanzas_domain::{
    BillingFrequency, LocalDate, Money, Movement, MovementKind, RecurringMovement, Subscription,
};

use crate::LedgerRepository;
use crate::insights::add_months;

/// Tope de repeticiones por recurrente en una sola pasada, para no generar
/// miles de movimientos si la fecha inicial quedó muy atrás.
pub const MAX_OCCURRENCES_PER_RUN: u32 = 120;

const fn step_months(frequency: BillingFrequency) -> u32 {
    match frequency {
        BillingFrequency::Monthly => 1,
        BillingFrequency::Yearly => 12,
    }
}

/// Resultado de calcular los vencidos hasta una fecha.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DuePlan {
    /// Movimientos que se crearían, con ids vacíos que asigna quien los guarda.
    pub movements: Vec<Movement>,
    /// Recurrentes con la próxima fecha ya adelantada.
    pub advanced: Vec<RecurringMovement>,
    /// Recurrentes que alcanzaron el tope y siguen vencidos.
    pub truncated: usize,
}

/// Calcula qué movimientos vencen hasta `today` (incluido). No guarda nada.
/// Las repeticiones se calculan siempre desde la fecha original, de modo que el
/// día 31 vuelve a 31 tras febrero dentro de la misma pasada.
pub fn plan_due(
    recurring: &[RecurringMovement],
    today: LocalDate,
    mut new_id: impl FnMut() -> String,
) -> DuePlan {
    let mut plan = DuePlan::default();
    for item in recurring {
        let step = step_months(item.frequency);
        let mut count = 0u32;
        while count < MAX_OCCURRENCES_PER_RUN {
            let date = add_months(item.next_date, count * step);
            if date > today {
                break;
            }
            if let Ok(movement) = Movement::new(
                new_id(),
                item.account_id.clone(),
                item.category.clone(),
                item.description.clone(),
                item.kind,
                item.amount,
                date,
            ) {
                plan.movements.push(movement);
            }
            count += 1;
        }
        if count > 0 {
            let mut advanced = item.clone();
            advanced.next_date = add_months(item.next_date, count * step);
            if advanced.next_date <= today {
                plan.truncated += 1;
            }
            plan.advanced.push(advanced);
        }
    }
    plan.movements.sort_by(|a, b| {
        a.occurred_on
            .cmp(&b.occurred_on)
            .then_with(|| a.id.cmp(&b.id))
    });
    plan
}

/// Confirma un plan: guarda los movimientos y adelanta las fechas de forma atómica.
/// Devuelve cuántos movimientos se crearon.
pub fn apply_due<R: LedgerRepository>(
    repository: &mut R,
    plan: DuePlan,
) -> Result<usize, R::Error> {
    let count = plan.movements.len();
    if count > 0 {
        repository.apply_recurring_atomically(plan.movements, plan.advanced)?;
    }
    Ok(count)
}

/// Un hecho previsto de un recurrente, con signo ya aplicado al saldo.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledItem {
    pub date: LocalDate,
    pub name: String,
    pub kind: MovementKind,
    pub amount: Money,
    pub balance_after: Money,
}

/// Cobros de suscripciones y recurrentes entre `from` y `until` (ambas incluidas),
/// en orden de fecha, con el saldo estimado tras cada uno. Los ingresos suman y
/// los gastos restan. Es una estimación: solo conoce lo guardado.
pub fn forecast_scheduled(
    subscriptions: &[Subscription],
    recurring: &[RecurringMovement],
    from: LocalDate,
    until: LocalDate,
    starting_balance: Money,
) -> Vec<ScheduledItem> {
    let mut events = Vec::<(LocalDate, String, MovementKind, Money)>::new();
    let mut collect = |name: &str,
                       kind: MovementKind,
                       amount: Money,
                       frequency: BillingFrequency,
                       first: LocalDate| {
        let step = step_months(frequency);
        for occurrence in 0..2_400u32 {
            let date = add_months(first, occurrence * step);
            if date > until {
                break;
            }
            if date >= from {
                events.push((date, name.to_owned(), kind, amount));
            }
        }
    };
    for item in subscriptions {
        collect(
            &item.name,
            MovementKind::Expense,
            item.amount,
            item.frequency,
            item.next_charge,
        );
    }
    for item in recurring {
        collect(
            &item.description,
            item.kind,
            item.amount,
            item.frequency,
            item.next_date,
        );
    }
    events.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut balance = starting_balance.cents();
    events
        .into_iter()
        .map(|(date, name, kind, amount)| {
            balance = match kind {
                MovementKind::Income => balance.saturating_add(amount.cents()),
                MovementKind::Expense => balance.saturating_sub(amount.cents()),
            };
            ScheduledItem {
                date,
                name,
                kind,
                amount,
                balance_after: Money::from_cents(balance),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: u16, m: u8, d: u8) -> LocalDate {
        LocalDate::new(y, m, d).unwrap()
    }

    fn rec(
        desc: &str,
        kind: MovementKind,
        cents: i64,
        freq: BillingFrequency,
        next: LocalDate,
    ) -> RecurringMovement {
        RecurringMovement::new(
            format!("r-{desc}"),
            "general".into(),
            "nómina".into(),
            desc.into(),
            kind,
            Money::from_cents(cents),
            freq,
            next,
        )
        .unwrap()
    }

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("m{n:03}")
        }
    }

    #[test]
    fn due_items_are_generated_up_to_today_and_the_date_advances() {
        let list = vec![rec(
            "Nómina",
            MovementKind::Income,
            200_000,
            BillingFrequency::Monthly,
            date(2026, 10, 31),
        )];
        let plan = plan_due(&list, date(2026, 12, 31), ids());
        let dates: Vec<_> = plan
            .movements
            .iter()
            .map(|m| m.occurred_on.to_iso8601())
            .collect();
        assert_eq!(dates, vec!["2026-10-31", "2026-11-30", "2026-12-31"]);
        assert_eq!(plan.advanced[0].next_date, date(2027, 1, 31));
        assert_eq!(plan.truncated, 0);
    }

    #[test]
    fn nothing_is_due_before_the_next_date_and_yearly_steps_twelve_months() {
        let list = vec![
            rec(
                "Seguro",
                MovementKind::Expense,
                30_000,
                BillingFrequency::Yearly,
                date(2027, 3, 1),
            ),
            rec(
                "Seguro viejo",
                MovementKind::Expense,
                10_000,
                BillingFrequency::Yearly,
                date(2025, 6, 15),
            ),
        ];
        let plan = plan_due(&list, date(2026, 12, 7), ids());
        assert_eq!(plan.movements.len(), 2);
        assert!(
            plan.movements
                .iter()
                .all(|m| m.description == "Seguro viejo")
        );
        assert_eq!(plan.advanced.len(), 1);
        assert_eq!(plan.advanced[0].next_date, date(2027, 6, 15));
        assert!(plan_due(&[], date(2026, 12, 7), ids()).movements.is_empty());
    }

    #[test]
    fn a_very_old_start_is_capped_and_reported() {
        let list = vec![rec(
            "Antigua",
            MovementKind::Expense,
            100,
            BillingFrequency::Monthly,
            date(2001, 1, 1),
        )];
        let plan = plan_due(&list, date(2026, 12, 7), ids());
        assert_eq!(plan.movements.len() as u32, MAX_OCCURRENCES_PER_RUN);
        assert_eq!(plan.truncated, 1);
    }

    #[test]
    fn forecast_adds_income_and_subtracts_expenses() {
        let list = vec![
            rec(
                "Nómina",
                MovementKind::Income,
                100_000,
                BillingFrequency::Monthly,
                date(2027, 1, 1),
            ),
            rec(
                "Alquiler",
                MovementKind::Expense,
                60_000,
                BillingFrequency::Monthly,
                date(2027, 1, 5),
            ),
        ];
        let items = forecast_scheduled(
            &[],
            &list,
            date(2026, 12, 7),
            date(2027, 2, 28),
            Money::from_cents(10_000),
        );
        let balances: Vec<_> = items.iter().map(|i| i.balance_after.cents()).collect();
        assert_eq!(balances, vec![110_000, 50_000, 150_000, 90_000]);
        assert_eq!(items[0].name, "Nómina");
    }

    #[test]
    fn forecast_mixes_subscriptions_with_recurring_in_date_order() {
        let sub = Subscription::new(
            "s".into(),
            "general".into(),
            "Música".into(),
            Money::from_cents(1_000),
            BillingFrequency::Monthly,
            date(2027, 1, 3),
        )
        .unwrap();
        let list = vec![rec(
            "Nómina",
            MovementKind::Income,
            100_000,
            BillingFrequency::Monthly,
            date(2027, 1, 1),
        )];
        let items = forecast_scheduled(
            &[sub],
            &list,
            date(2026, 12, 7),
            date(2027, 1, 31),
            Money::ZERO,
        );
        let names: Vec<_> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["Nómina", "Música"]);
        assert_eq!(items[1].balance_after.cents(), 99_000);
    }
}
