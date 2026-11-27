//! Non-standard mock token contracts for compatibility and adversarial testing.
//!
//! Provides five SEP-41-compatible mock tokens that model edge cases and
//! misbehaving asset behaviors:
//! - [`FeeOnTransferTokenContract`]: deducts a configurable fee on every transfer.
//! - [`RebasingTokenContract`]: stores internal shares scaled by a mutable multiplier.
//! - [`NoOpTransferTokenContract`]: returns success from `transfer` without moving balances.
//! - [`PanickingTokenContract`]: panics/reverts inside `transfer` when enabled.
//! - [`UnusualDecimalTokenContract`]: reports a configurable decimal precision (e.g. 0, 2, 18, 24).

use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, String, Symbol};

#[contracttype]
#[derive(Clone)]
pub enum NonStdTokenKey {
    Balance(Address),
    Allowance(Address, Address),
    Decimals,
    FeeBps,
    MultiplierBps,
    TransferSlipBps,
    ShouldPanic,
}

fn read_i128(env: &Env, key: &NonStdTokenKey, default: i128) -> i128 {
    env.storage().instance().get(key).unwrap_or(default)
}

fn write_i128(env: &Env, key: &NonStdTokenKey, val: i128) {
    env.storage().instance().set(key, &val);
}

fn spend_allowance(env: &Env, from: &Address, spender: &Address, amount: i128) {
    let key = NonStdTokenKey::Allowance(from.clone(), spender.clone());
    let allowance = read_i128(env, &key, 0);
    if allowance < amount {
        panic!("Insufficient allowance");
    }
    write_i128(env, &key, allowance - amount);
}

fn set_allowance(env: &Env, from: &Address, spender: &Address, amount: i128) {
    if amount < 0 {
        panic!("Negative allowance");
    }
    write_i128(
        env,
        &NonStdTokenKey::Allowance(from.clone(), spender.clone()),
        amount,
    );
}

// ---------------------------------------------------------------------------
// 1. FeeOnTransferTokenContract
// ---------------------------------------------------------------------------

pub mod fee_on_transfer_token {
    use super::*;

    /// Mock token that deducts a fee (default 1000 bps = 10%) on every transfer,
    /// crediting `amount - fee` to the recipient.
    #[contract]
    pub struct FeeOnTransferTokenContract;

#[contractimpl]
impl FeeOnTransferTokenContract {
    pub fn set_fee_bps(env: Env, fee_bps: u32) {
        env.storage()
            .instance()
            .set(&NonStdTokenKey::FeeBps, &fee_bps);
    }

    pub fn fee_bps(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&NonStdTokenKey::FeeBps)
            .unwrap_or(1_000)
    }

    pub fn mint(env: Env, to: Address, amount: i128) {
        let key = NonStdTokenKey::Balance(to);
        let bal = read_i128(&env, &key, 0);
        write_i128(&env, &key, bal + amount);
    }

    pub fn balance(env: Env, id: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Balance(id), 0)
    }

    pub fn allowance(env: Env, from: Address, spender: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Allowance(from, spender), 0)
    }

    pub fn approve(
        env: Env,
        from: Address,
        spender: Address,
        amount: i128,
        _expiration_ledger: u32,
    ) {
        from.require_auth();
        set_allowance(&env, &from, &spender, amount);
    }

    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
        from.require_auth();
        Self::move_with_fee(&env, &from, &to, amount);
    }

    pub fn transfer_from(env: Env, spender: Address, from: Address, to: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
        Self::move_with_fee(&env, &from, &to, amount);
    }

    pub fn burn(env: Env, from: Address, amount: i128) {
        from.require_auth();
        let key = NonStdTokenKey::Balance(from);
        let bal = read_i128(&env, &key, 0);
        if amount > bal {
            panic!("Insufficient balance");
        }
        write_i128(&env, &key, bal - amount);
    }

    pub fn burn_from(env: Env, spender: Address, from: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
        let key = NonStdTokenKey::Balance(from);
        let bal = read_i128(&env, &key, 0);
        if amount > bal {
            panic!("Insufficient balance");
        }
        write_i128(&env, &key, bal - amount);
    }

    pub fn decimals(_env: Env) -> u32 {
        7
    }

    pub fn name(env: Env) -> String {
        String::from_str(&env, "FeeOnTransferMock")
    }

    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "FOT")
    }

    fn move_with_fee(env: &Env, from: &Address, to: &Address, amount: i128) {
        if amount < 0 {
            panic!("Negative amount");
        }
        let from_key = NonStdTokenKey::Balance(from.clone());
        let from_bal = read_i128(env, &from_key, 0);
        if amount > from_bal {
            panic!("Insufficient balance");
        }
        write_i128(env, &from_key, from_bal - amount);

        let bps = Self::fee_bps(env.clone()) as i128;
        let mut fee = (amount * bps) / 10_000;
        if bps > 0 && amount > 0 && fee == 0 {
            fee = 1;
        }
        let received = amount - fee;

        let to_key = NonStdTokenKey::Balance(to.clone());
        let to_bal = read_i128(env, &to_key, 0);
        write_i128(env, &to_key, to_bal + received);

        env.events().publish(
            (Symbol::new(env, "Transfer"), from.clone(), to.clone()),
            received,
        );
    }
}

pub struct FeeOnTransferToken;

impl FeeOnTransferToken {
    pub fn register(env: &Env) -> (FeeOnTransferTokenContractClient<'_>, Address) {
        let id = env.register(FeeOnTransferTokenContract, ());
        let client = FeeOnTransferTokenContractClient::new(env, &id);
        (client, id)
    }
}
}
pub use fee_on_transfer_token::{
    FeeOnTransferToken, FeeOnTransferTokenContract, FeeOnTransferTokenContractClient,
};

// ---------------------------------------------------------------------------
// 2. RebasingTokenContract
// ---------------------------------------------------------------------------

pub mod rebasing_token {
    use super::*;

    /// Mock rebasing token that stores internal shares and scales balances by a
    /// mutable `multiplier_bps` (default 10_000 = 1.0x). Can also apply a
    /// transfer-time slip (`transfer_slip_bps`, default 0) to model rounding/rebase
    /// drift during transfers.
    #[contract]
    pub struct RebasingTokenContract;

#[contractimpl]
impl RebasingTokenContract {
    pub fn rebase(env: Env, multiplier_bps: i128) {
        if multiplier_bps <= 0 {
            panic!("Invalid multiplier");
        }
        write_i128(&env, &NonStdTokenKey::MultiplierBps, multiplier_bps);
    }

    pub fn multiplier_bps(env: Env) -> i128 {
        read_i128(&env, &NonStdTokenKey::MultiplierBps, 10_000)
    }

    pub fn set_transfer_slip_bps(env: Env, slip_bps: u32) {
        env.storage()
            .instance()
            .set(&NonStdTokenKey::TransferSlipBps, &slip_bps);
    }

    pub fn mint(env: Env, to: Address, amount: i128) {
        let mult = Self::multiplier_bps(env.clone());
        let shares = (amount * 10_000) / mult;
        let key = NonStdTokenKey::Balance(to);
        let current_shares = read_i128(&env, &key, 0);
        write_i128(&env, &key, current_shares + shares);
    }

    pub fn balance(env: Env, id: Address) -> i128 {
        let shares = read_i128(&env, &NonStdTokenKey::Balance(id), 0);
        let mult = Self::multiplier_bps(env.clone());
        (shares * mult) / 10_000
    }

    pub fn allowance(env: Env, from: Address, spender: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Allowance(from, spender), 0)
    }

    pub fn approve(
        env: Env,
        from: Address,
        spender: Address,
        amount: i128,
        _expiration_ledger: u32,
    ) {
        from.require_auth();
        set_allowance(&env, &from, &spender, amount);
    }

    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
        from.require_auth();
        Self::move_rebased(&env, &from, &to, amount);
    }

    pub fn transfer_from(env: Env, spender: Address, from: Address, to: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
        Self::move_rebased(&env, &from, &to, amount);
    }

    pub fn burn(env: Env, from: Address, amount: i128) {
        from.require_auth();
        let mult = Self::multiplier_bps(env.clone());
        let shares_needed = (amount * 10_000) / mult;
        let key = NonStdTokenKey::Balance(from);
        let current = read_i128(&env, &key, 0);
        if shares_needed > current {
            panic!("Insufficient balance");
        }
        write_i128(&env, &key, current - shares_needed);
    }

    pub fn burn_from(env: Env, spender: Address, from: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
        let mult = Self::multiplier_bps(env.clone());
        let shares_needed = (amount * 10_000) / mult;
        let key = NonStdTokenKey::Balance(from);
        let current = read_i128(&env, &key, 0);
        if shares_needed > current {
            panic!("Insufficient balance");
        }
        write_i128(&env, &key, current - shares_needed);
    }

    pub fn decimals(_env: Env) -> u32 {
        7
    }

    pub fn name(env: Env) -> String {
        String::from_str(&env, "RebasingMock")
    }

    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "RBS")
    }

    fn move_rebased(env: &Env, from: &Address, to: &Address, amount: i128) {
        if amount < 0 {
            panic!("Negative amount");
        }
        let mult = Self::multiplier_bps(env.clone());
        let from_bal = Self::balance(env.clone(), from.clone());
        if amount > from_bal {
            panic!("Insufficient balance");
        }
        let shares_out = (amount * 10_000) / mult;
        let slip_bps: u32 = env
            .storage()
            .instance()
            .get(&NonStdTokenKey::TransferSlipBps)
            .unwrap_or(0);
        let slip = if slip_bps > 0 && shares_out > 0 {
            ((shares_out * (slip_bps as i128)) / 10_000).max(1)
        } else {
            0
        };
        let shares_in = shares_out - slip;

        let from_key = NonStdTokenKey::Balance(from.clone());
        let from_shares = read_i128(env, &from_key, 0);
        write_i128(env, &from_key, from_shares - shares_out);

        let to_key = NonStdTokenKey::Balance(to.clone());
        let to_shares = read_i128(env, &to_key, 0);
        write_i128(env, &to_key, to_shares + shares_in);
    }
}

pub struct RebasingToken;

impl RebasingToken {
    pub fn register(env: &Env) -> (RebasingTokenContractClient<'_>, Address) {
        let id = env.register(RebasingTokenContract, ());
        let client = RebasingTokenContractClient::new(env, &id);
        (client, id)
    }
}
}
pub use rebasing_token::{
    RebasingToken, RebasingTokenContract, RebasingTokenContractClient,
};

// ---------------------------------------------------------------------------
// 3. NoOpTransferTokenContract (transfer returns without moving)
// ---------------------------------------------------------------------------

pub mod noop_transfer_token {
    use super::*;

    /// Mock token whose `transfer` and `transfer_from` succeed without updating
    /// any balances.
    #[contract]
    pub struct NoOpTransferTokenContract;

#[contractimpl]
impl NoOpTransferTokenContract {
    pub fn mint(env: Env, to: Address, amount: i128) {
        let key = NonStdTokenKey::Balance(to);
        let bal = read_i128(&env, &key, 0);
        write_i128(&env, &key, bal + amount);
    }

    pub fn balance(env: Env, id: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Balance(id), 0)
    }

    pub fn allowance(env: Env, from: Address, spender: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Allowance(from, spender), 0)
    }

    pub fn approve(
        env: Env,
        from: Address,
        spender: Address,
        amount: i128,
        _expiration_ledger: u32,
    ) {
        from.require_auth();
        set_allowance(&env, &from, &spender, amount);
    }

    pub fn transfer(_env: Env, from: Address, _to: Address, _amount: i128) {
        from.require_auth();
        // Intentionally returns without moving balances.
    }

    pub fn transfer_from(
        _env: Env,
        spender: Address,
        _from: Address,
        _to: Address,
        _amount: i128,
    ) {
        spender.require_auth();
        // Intentionally returns without moving balances.
    }

    pub fn burn(env: Env, from: Address, amount: i128) {
        from.require_auth();
        let key = NonStdTokenKey::Balance(from);
        let bal = read_i128(&env, &key, 0);
        write_i128(&env, &key, (bal - amount).max(0));
    }

    pub fn burn_from(env: Env, spender: Address, from: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
    }

    pub fn decimals(_env: Env) -> u32 {
        7
    }

    pub fn name(env: Env) -> String {
        String::from_str(&env, "NoOpTransferMock")
    }

    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "NOOP")
    }
}

pub struct NoOpTransferToken;

impl NoOpTransferToken {
    pub fn register(env: &Env) -> (NoOpTransferTokenContractClient<'_>, Address) {
        let id = env.register(NoOpTransferTokenContract, ());
        let client = NoOpTransferTokenContractClient::new(env, &id);
        (client, id)
    }
}
}
pub use noop_transfer_token::{
    NoOpTransferToken, NoOpTransferTokenContract, NoOpTransferTokenContractClient,
};

// ---------------------------------------------------------------------------
// 4. PanickingTokenContract
// ---------------------------------------------------------------------------

pub mod panicking_token {
    use super::*;

    /// Mock token whose `transfer` and `transfer_from` panic when `should_panic`
    /// is enabled (default `true`).
    #[contract]
    pub struct PanickingTokenContract;

#[contractimpl]
impl PanickingTokenContract {
    pub fn set_should_panic(env: Env, should_panic: bool) {
        env.storage()
            .instance()
            .set(&NonStdTokenKey::ShouldPanic, &should_panic);
    }

    pub fn should_panic(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&NonStdTokenKey::ShouldPanic)
            .unwrap_or(true)
    }

    pub fn mint(env: Env, to: Address, amount: i128) {
        let key = NonStdTokenKey::Balance(to);
        let bal = read_i128(&env, &key, 0);
        write_i128(&env, &key, bal + amount);
    }

    pub fn balance(env: Env, id: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Balance(id), 0)
    }

    pub fn allowance(env: Env, from: Address, spender: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Allowance(from, spender), 0)
    }

    pub fn approve(
        env: Env,
        from: Address,
        spender: Address,
        amount: i128,
        _expiration_ledger: u32,
    ) {
        from.require_auth();
        set_allowance(&env, &from, &spender, amount);
    }

    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
        from.require_auth();
        if Self::should_panic(env.clone()) {
            panic!("PanickingToken: transfer reverted");
        }
        let from_key = NonStdTokenKey::Balance(from);
        let from_bal = read_i128(&env, &from_key, 0);
        if amount > from_bal {
            panic!("Insufficient balance");
        }
        write_i128(&env, &from_key, from_bal - amount);
        let to_key = NonStdTokenKey::Balance(to);
        let to_bal = read_i128(&env, &to_key, 0);
        write_i128(&env, &to_key, to_bal + amount);
    }

    pub fn transfer_from(env: Env, spender: Address, from: Address, to: Address, amount: i128) {
        spender.require_auth();
        if Self::should_panic(env.clone()) {
            panic!("PanickingToken: transfer_from reverted");
        }
        spend_allowance(&env, &from, &spender, amount);
        let from_key = NonStdTokenKey::Balance(from);
        let from_bal = read_i128(&env, &from_key, 0);
        if amount > from_bal {
            panic!("Insufficient balance");
        }
        write_i128(&env, &from_key, from_bal - amount);
        let to_key = NonStdTokenKey::Balance(to);
        let to_bal = read_i128(&env, &to_key, 0);
        write_i128(&env, &to_key, to_bal + amount);
    }

    pub fn burn(env: Env, from: Address, amount: i128) {
        from.require_auth();
        let key = NonStdTokenKey::Balance(from);
        let bal = read_i128(&env, &key, 0);
        write_i128(&env, &key, bal - amount);
    }

    pub fn burn_from(env: Env, spender: Address, from: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
    }

    pub fn decimals(_env: Env) -> u32 {
        7
    }

    pub fn name(env: Env) -> String {
        String::from_str(&env, "PanickingMock")
    }

    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "PNC")
    }
}

pub struct PanickingToken;

impl PanickingToken {
    pub fn register(env: &Env) -> (PanickingTokenContractClient<'_>, Address) {
        let id = env.register(PanickingTokenContract, ());
        let client = PanickingTokenContractClient::new(env, &id);
        (client, id)
    }
}
}
pub use panicking_token::{
    PanickingToken, PanickingTokenContract, PanickingTokenContractClient,
};

// ---------------------------------------------------------------------------
// 5. UnusualDecimalTokenContract
// ---------------------------------------------------------------------------

pub mod unusual_decimal_token {
    use super::*;

    /// Mock standard-transfer token with configurable decimals (default 18;
    /// supports 0, 2, 6, 7, 18, 24, etc.).
    #[contract]
    pub struct UnusualDecimalTokenContract;

#[contractimpl]
impl UnusualDecimalTokenContract {
    pub fn set_decimals(env: Env, decimals: u32) {
        env.storage()
            .instance()
            .set(&NonStdTokenKey::Decimals, &decimals);
    }

    pub fn decimals(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&NonStdTokenKey::Decimals)
            .unwrap_or(18)
    }

    pub fn mint(env: Env, to: Address, amount: i128) {
        let key = NonStdTokenKey::Balance(to);
        let bal = read_i128(&env, &key, 0);
        write_i128(&env, &key, bal + amount);
    }

    pub fn balance(env: Env, id: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Balance(id), 0)
    }

    pub fn allowance(env: Env, from: Address, spender: Address) -> i128 {
        read_i128(&env, &NonStdTokenKey::Allowance(from, spender), 0)
    }

    pub fn approve(
        env: Env,
        from: Address,
        spender: Address,
        amount: i128,
        _expiration_ledger: u32,
    ) {
        from.require_auth();
        set_allowance(&env, &from, &spender, amount);
    }

    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
        from.require_auth();
        Self::move_exact(&env, &from, &to, amount);
    }

    pub fn transfer_from(env: Env, spender: Address, from: Address, to: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
        Self::move_exact(&env, &from, &to, amount);
    }

    pub fn burn(env: Env, from: Address, amount: i128) {
        from.require_auth();
        let key = NonStdTokenKey::Balance(from);
        let bal = read_i128(&env, &key, 0);
        if amount > bal {
            panic!("Insufficient balance");
        }
        write_i128(&env, &key, bal - amount);
    }

    pub fn burn_from(env: Env, spender: Address, from: Address, amount: i128) {
        spender.require_auth();
        spend_allowance(&env, &from, &spender, amount);
        let key = NonStdTokenKey::Balance(from);
        let bal = read_i128(&env, &key, 0);
        if amount > bal {
            panic!("Insufficient balance");
        }
        write_i128(&env, &key, bal - amount);
    }

    pub fn name(env: Env) -> String {
        String::from_str(&env, "UnusualDecimalMock")
    }

    pub fn symbol(env: Env) -> String {
        String::from_str(&env, "UDEC")
    }

    fn move_exact(env: &Env, from: &Address, to: &Address, amount: i128) {
        if amount < 0 {
            panic!("Negative amount");
        }
        let from_key = NonStdTokenKey::Balance(from.clone());
        let from_bal = read_i128(env, &from_key, 0);
        if amount > from_bal {
            panic!("Insufficient balance");
        }
        write_i128(env, &from_key, from_bal - amount);
        let to_key = NonStdTokenKey::Balance(to.clone());
        let to_bal = read_i128(env, &to_key, 0);
        write_i128(env, &to_key, to_bal + amount);
    }
}

pub struct UnusualDecimalToken;

impl UnusualDecimalToken {
    pub fn register(env: &Env, decimals: u32) -> (UnusualDecimalTokenContractClient<'_>, Address) {
        let id = env.register(UnusualDecimalTokenContract, ());
        let client = UnusualDecimalTokenContractClient::new(env, &id);
        client.set_decimals(&decimals);
        (client, id)
    }
}
}
pub use unusual_decimal_token::{
    UnusualDecimalToken, UnusualDecimalTokenContract, UnusualDecimalTokenContractClient,
};
