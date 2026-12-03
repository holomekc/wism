//! Visibility conditions of the official client are small C# boolean expressions over the
//! bus topology (`Busconfig`), the current device (`This`), the user and parameter values.
//! They are parsed once and evaluated with C# nullable ("lifted") semantics.

#![allow(clippy::panic)]

use std::collections::HashMap;

use rust_decimal::Decimal;
use wism_model::condition::{Arg, BusMethod, Condition, Environment, ThisMethod, User, Val};

#[derive(Default)]
struct Env {
    bus: HashMap<(BusMethod, Vec<Arg>), Val>,
    this: HashMap<(ThisMethod, Vec<Arg>), Val>,
    values: HashMap<u32, Decimal>,
    user: Option<User>,
}

impl Environment for Env {
    fn busconfig(&self, method: BusMethod, args: &[Arg]) -> Val {
        self.bus
            .get(&(method, args.to_vec()))
            .cloned()
            .unwrap_or(if method.returns_number() {
                Val::Number(None)
            } else {
                Val::Bool(false)
            })
    }
    fn this(&self, method: ThisMethod, args: &[Arg]) -> Val {
        self.this
            .get(&(method, args.to_vec()))
            .cloned()
            .unwrap_or(if method.returns_number() {
                Val::Number(None)
            } else {
                Val::Bool(false)
            })
    }
    fn user(&self) -> Option<User> {
        self.user
    }
    fn value(&self, ptid: u32) -> Option<Decimal> {
        self.values.get(&ptid).copied()
    }
}

fn eval(src: &str, env: &Env) -> bool {
    Condition::parse(src)
        .unwrap_or_else(|e| panic!("{src}: {e}"))
        .met(env)
}

fn num(n: i64) -> Val {
    Val::Number(Some(Decimal::from(n)))
}

#[test]
fn constants() {
    let env = Env::default();
    assert!(eval("True", &env));
    assert!(!eval("False", &env));
}

#[test]
fn topology_calls_with_literal_and_nested_arguments() {
    let mut env = Env::default();
    env.bus
        .insert((BusMethod::HasMK, vec![Arg::Int(1)]), Val::Bool(true));
    env.bus
        .insert((BusMethod::HasBM, vec![Arg::Int(3)]), Val::Bool(true));
    env.this
        .insert((ThisMethod::GetDeviceIndex, vec![]), num(3));
    assert!(eval("Busconfig.HasMK(1) && !Busconfig.HasBM(1)", &env));
    assert!(eval("Busconfig.HasBM(This.GetDeviceIndex())", &env));
    assert!(!eval(
        "!Busconfig.HasBM(This.GetDeviceIndex()) || Busconfig.HasHK()",
        &env
    ));
}

#[test]
fn string_arguments() {
    let mut env = Env::default();
    env.bus.insert(
        (BusMethod::IsHG1, vec![Arg::Text("CGB-2".into())]),
        Val::Bool(true),
    );
    env.bus.insert(
        (
            BusMethod::GetFirmwareComputed,
            vec![Arg::Text("BM-2".into()), Arg::Int(0)],
        ),
        num(240),
    );
    assert!(eval("Busconfig.IsHG1(\"CGB-2\")", &env));
    assert!(!eval("Busconfig.IsHG1(\"TOB\")", &env));
    assert!(eval(
        "Busconfig.GetFirmwareComputed(\"BM-2\", 0) >= 240",
        &env
    ));
    assert!(!eval(
        "Busconfig.GetFirmwareComputed(\"BM-2\", 0) < (decimal?)240m",
        &env
    ));
}

#[test]
fn precedence_and_parentheses() {
    let env = Env::default();
    // && binds tighter than ||
    assert!(eval("True || False && False", &env));
    assert!(!eval("(True || False) && False", &env));
    assert!(eval("!(False && True)", &env));
    assert!(eval("!!True", &env));
}

#[test]
fn integer_comparisons() {
    let mut env = Env::default();
    env.this.insert((ThisMethod::CfgIdx, vec![]), num(8));
    assert!(eval("This.CfgIdx() != 1 && This.CfgIdx() != 2", &env));
    assert!(eval("This.CfgIdx() == 8", &env));
    assert!(eval("This.CfgIdx() > 7 && This.CfgIdx() <= 8", &env));
}

#[test]
fn lifted_nullable_semantics() {
    let mut env = Env::default();
    env.values.insert(660129, Decimal::ONE);
    // a missing value is null: equality with a number is false, inequality true
    assert!(!eval("resolveValueFunc(660138) == (decimal?)6", &env));
    assert!(eval("resolveValueFunc(660138) != (decimal?)6", &env));
    assert!(eval(
        "!(resolveValueFunc(660138) == (decimal?)6) || !(resolveValueFunc(660129) == (decimal?)1)",
        &env
    ));
    // ordering with null is always false, in both directions
    assert!(!eval("resolveValueFunc(1) < (decimal?)5", &env));
    assert!(!eval("resolveValueFunc(1) >= (decimal?)5", &env));
    // null == null
    assert!(eval("resolveValueFunc(1) == null", &env));
    assert!(!eval("resolveValueFunc(660129) == null", &env));
    assert!(eval(
        "resolveValueFunc(660129).HasValue && !resolveValueFunc(2).HasValue",
        &env
    ));
    // decimal literals
    assert!(eval(
        "resolveValueFunc(660129) == 1.0m && resolveValueFunc(660129) < 1.5m",
        &env
    ));
}

#[test]
fn user_conditions() {
    let mut env = Env::default();
    assert!(eval("User == null || User.HasReadOnly()", &env));
    assert!(!eval("User != null && !User.IsApp()", &env));
    env.user = Some(User {
        read_only: false,
        app: false,
        expert: true,
    });
    assert!(!eval("User == null || User.HasReadOnly()", &env));
    assert!(eval(
        "User != null && !User.IsApp() && User.IsExpert()",
        &env
    ));
}

#[test]
fn rejects_what_it_does_not_understand() {
    for src in [
        "",
        "Busconfig.HasUnicorn(1)",
        "Busconfig.HasMK()",
        "Busconfig.HasMK(1, 2)",
        "Busconfig.HasMK(1",
        "Busconfig.HasMK(1) &&",
        "This.CfgIdx()",
        "This.CfgIdx() == True",
        "Busconfig.HasMK(1) == 1",
        "resolveValueFunc(1)",
        "User == 1",
        "1 + 2",
        "Busconfig.HasMK(1) garbage",
    ] {
        assert!(Condition::parse(src).is_err(), "{src:?} should be rejected");
    }
}

#[test]
fn reports_value_dependencies() {
    let c = Condition::parse(
        "resolveValueFunc(10) == 1 || Busconfig.HasMK(1) && resolveValueFunc(20).HasValue",
    )
    .unwrap();
    assert_eq!(c.value_dependencies(), vec![10, 20]);
}

#[test]
fn integer_arguments_must_be_numbers() {
    assert!(Condition::parse("Busconfig.HasMK(null)").is_err());
    assert!(Condition::parse("Busconfig.HasMK(\"1\")").is_err());
    assert!(
        Condition::parse("Busconfig.HasMK(resolveValueFunc(1))").is_err(),
        "nullable values are not integers"
    );
}

#[test]
fn errors_point_at_the_offending_input() {
    let e = Condition::parse("True && This.CfgIdx()").unwrap_err();
    assert_eq!(e.position, 8);
    let e = Condition::parse("Busconfig.HasMK(1) && Busconfig.HasMK(\"x\")").unwrap_err();
    assert_eq!(e.position, 38);
}
