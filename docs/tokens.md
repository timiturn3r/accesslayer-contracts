# Supported Token Requirements

This document specifies the SEP-41 token behavior requirements, transfer accounting guarantees, and admin allowlist controls enforced by AccessLayer contracts.

## Supported Token Requirements

To preserve reserve, escrow, dividend, and reward accounting invariants, all payment, bond, swap, dividend, stream, and reward tokens must satisfy the following requirements:

1. **Exact-Amount Transfers (No Fee-on-Transfer)**
   - `transfer` and `transfer_from` must credit the recipient's balance by the exact `amount` requested.
   - Tokens that deduct a transfer fee, burn a portion on transfer, or otherwise deliver less than `amount` are **unsupported** and rejected.

2. **Non-Rebasing Balances**
   - Token balances must not mutate autonomously between invocations or suffer share-conversion rounding slip during transfers.
   - Any inbound or outbound transfer whose recipient balance delta differs from `expected_amount` is rejected.

3. **State-Updating Transfers (No Silent No-Ops)**
   - A `transfer` call that returns without increasing the recipient's balance by `expected_amount` is treated as a failed transfer and rejected.

4. **Atomic Revert Safety (Panicking Tokens)**
   - Tokens that panic or trap inside `transfer` / `transfer_from` revert the entire Soroban transaction atomically, leaving all contract state, reserves, and balances unchanged.

5. **Decimal Precision**
   - Multi-asset payment normalization (`to_internal` / `from_internal`) normalizes tokens with `0..=24` decimals to AccessLayer's 7-decimal internal accounting scale, rounding in favor of the protocol.
   - Tokens with `decimals > 24` are rejected with `ContractError::InvalidVaultInput`.

## Inbound & Outbound Balance Verification

All token-custodying entrypoints use `common::token::transfer_in_checked` (for inbound transfers into the contract) and `common::token::transfer_checked` (for direct/outbound transfers).

Before invoking `TokenClient::transfer`, the contract records the recipient's `balance()` before the transfer, executes the transfer, and reads `balance()` again. If `after - before != expected_amount`, the call immediately reverts with `Error::UnsupportedToken` (`ContractError::UnsupportedToken` / `BondError::UnsupportedToken`) before any reserve, escrow, supply, or claim accounting is updated.

## Admin Allowlist Controls

Only tokens explicitly vetted by the protocol admin may be configured for multi-asset payments:

- `allowlist_token(admin, token)` — adds a vetted token to the allowlist (admin-only).
- `remove_allowlisted_token(admin, token)` — removes a token from the allowlist (admin-only).
- `is_token_allowlisted(token)` — queries allowlist status.
- `configure_vetted_payment_asset(admin, token, decimals, rate_oracle)` — configures a payment asset only if `is_token_allowlisted(token)` is `true`, otherwise reverting with `ContractError::UnsupportedToken`.
- `buy_with_token` / `sell_with_token` — enforce allowlist membership, checked transfers, and `AssetReserve` / `token_rescue` balance tracking.

## Test Coverage

Non-standard mock tokens live in `test-utils/src/mock_tokens.rs`:

- `FeeOnTransferTokenContract`
- `RebasingTokenContract`
- `NoOpTransferTokenContract`
- `PanickingTokenContract`
- `UnusualDecimalTokenContract`

Compatibility tests in `creator-keys/src/test_issue_1327.rs` and `holder-rewards/src/test.rs` verify buy, sell, escrow, claim, and distribution paths against all five mock behaviors.
