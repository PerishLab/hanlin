use crate::error::{Class, Fault, Outcome};
use crate::model::{Binding, Formation, Plan};
use crate::store::Store;
use serde_json::Value;

pub fn binding(bound: &Binding) -> Outcome<Value> {
    let mut view = serde_json::to_value(bound).map_err(fault)?;
    conceal(bound, &mut view);
    Ok(view)
}

pub fn formation(form: &Formation) -> Outcome<Value> {
    let mut view = serde_json::to_value(form).map_err(fault)?;
    for (name, seat) in &form.seats {
        let history = &mut view["seats"][name]["history"];
        for (index, bound) in seat.history.iter().enumerate() {
            conceal(bound, &mut history[index]);
        }
    }
    Ok(view)
}

fn conceal(bound: &Binding, view: &mut Value) {
    if bound.snapshot.selected().is_none() {
        for field in ["vendor", "model", "effort", "confirmed"] {
            view["snapshot"][field] = Value::Null;
        }
    }
}

fn fault(error: serde_json::Error) -> Fault {
    Fault::new(Class::State, error.to_string())
}

impl Store {
    pub fn project(&self, plan: &mut Plan) {
        if self
            .ledger
            .formations
            .get(&plan.formation)
            .and_then(|form| form.seats.get(&plan.seat))
            .and_then(|seat| seat.history.iter().find(|bound| bound.id == plan.previous))
            .is_some_and(|bound| bound.snapshot.selected().is_none())
        {
            plan.prior = None;
        }
    }
}
