//! Shared token transfer safety helpers.
//!
//! Verifies that inbound and direct SEP-41 token transfers deliver the exact
//! expected amount by comparing recipient balances before and after transfer.

use soroban_sdk::{contracterror, token::TokenClient, Address, Env};

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// The token delivered a different amount than expected (e.g. fee-on-transfer,
    /// rebasing slip, or no-op transfer) or is not on the allowlist.
    UnsupportedToken = 1,
}

/// Transfers `expected_amount` of `token` from `from` into the current contract
/// and verifies that the contract's balance increased by exactly `expected_amount`.
pub fn transfer_in_checked(
    env: &Env,
    token: &Address,
    from: &Address,
    expected_amount: i128,
) -> Result<i128, Error> {
    transfer_checked(env, token, from, &env.current_contract_address(), expected_amount)
}

/// Transfers `expected_amount` of `token` from `from` to `to` and verifies that
/// `to`'s balance increased by exactly `expected_amount`.
pub fn transfer_checked(
    env: &Env,
    token: &Address,
    from: &Address,
    to: &Address,
    expected_amount: i128,
) -> Result<i128, Error> {
    if expected_amount <= 0 {
        return Err(Error::UnsupportedToken);
    }
    let client = TokenClient::new(env, token);
    let before = client.balance(to);
    client.transfer(from, to, &expected_amount);
    let after = client.balance(to);
    let received = after.checked_sub(before).ok_or(Error::UnsupportedToken)?;
    if received != expected_amount {
        return Err(Error::UnsupportedToken);
    }
    Ok(received)
}

