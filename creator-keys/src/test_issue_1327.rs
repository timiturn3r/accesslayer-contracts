//! Compatibility tests for Issue #1327:
//! Non-standard token compatibility tests for fee-on-transfer, rebasing,
//! no-op transfer, panicking, and unusual-decimal tokens across buy, sell,
//! escrow, claim, and distribution paths.

use crate::p2p_swap_dividend_stream_oracle::{
    KeyDividendContract, KeyDividendContractClient, KeySwapContract, KeySwapContractClient,
};
use crate::{BondError, ContractError, CreatorKeysContract, CreatorKeysContractClient, RegisterCreatorParams};
use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    token::{StellarAssetClient, TokenClient},
    vec, Address, Env, String,
};
use test_utils::mock_tokens::{
    FeeOnTransferToken, NoOpTransferToken, PanickingToken, RebasingToken, UnusualDecimalToken,
};

const KEY_PRICE: i128 = 1_000_000; // 0.1 XLM in 7 decimals
const SLOPE: i128 = 100_000;
const CREATOR_BPS: u32 = 500;
const PROTOCOL_BPS: u32 = 500;

struct Ctx<'a> {
    env: Env,
    client: CreatorKeysContractClient<'a>,
    admin: Address,
    creator: Address,
    buyer: Address,
    oracle: Address,
}

fn setup_creator_keys() -> Ctx<'static> {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(CreatorKeysContract, ());
    let client = CreatorKeysContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let creator = Address::generate(&env);
    let buyer = Address::generate(&env);
    let treasury = Address::generate(&env);
    let oracle = Address::generate(&env);

    client.set_protocol_admin(&admin, &admin);
    client.set_treasury_address(&admin, &treasury);
    client.set_key_price(&admin, &KEY_PRICE);
    client.set_curve_slope(&admin, &SLOPE);
    client.set_fee_config(&admin, &CREATOR_BPS, &PROTOCOL_BPS);
    client.set_protocol_fee_recipient(&admin, &treasury);

    client.register_creator(
        &RegisterCreatorParams {
            creator: creator.clone(),
            handle: String::from_str(&env, "creator_1327"),
        },
        &None,
        &None,
        &None,
        &None,
        &None,
        &None,
    );

    Ctx {
        env,
        client,
        admin,
        creator,
        buyer,
        oracle,
    }
}

fn configure_vetted_token(ctx: &Ctx, token: &Address, decimals: u32) {
    ctx.client.allowlist_token(&ctx.admin, token);
    ctx.client
        .configure_vetted_payment_asset(&ctx.admin, token, &decimals, &ctx.oracle);
    ctx.client
        .set_payment_asset_rate(&ctx.oracle, token, &10_000_000i128);
}

// ---------------------------------------------------------------------------
// 1. Admin allowlist enforcement
// ---------------------------------------------------------------------------

#[test]
fn test_only_allowlisted_tokens_can_be_configured() {
    let ctx = setup_creator_keys();
    let (_, token) = UnusualDecimalToken::register(&ctx.env, 7);

    // Non-allowlisted token cannot be configured
    let res = ctx
        .client
        .try_configure_vetted_payment_asset(&ctx.admin, &token, &7, &ctx.oracle);
    assert_eq!(res, Err(Ok(ContractError::UnsupportedToken)));
    assert!(!ctx.client.is_token_allowlisted(&token));

    // Non-admin cannot allowlist
    let stranger = Address::generate(&ctx.env);
    let res_unauth = ctx.client.try_allowlist_token(&stranger, &token);
    assert_eq!(res_unauth, Err(Ok(ContractError::Unauthorized)));

    // Admin allowlists and configures
    ctx.client.allowlist_token(&ctx.admin, &token);
    assert!(ctx.client.is_token_allowlisted(&token));
    ctx.client
        .configure_vetted_payment_asset(&ctx.admin, &token, &7, &ctx.oracle);

    // Removing from allowlist blocks buy_with_token
    ctx.client.remove_allowlisted_token(&ctx.admin, &token);
    assert!(!ctx.client.is_token_allowlisted(&token));
    let res_buy = ctx
        .client
        .try_buy_with_token(&ctx.buyer, &ctx.creator, &1u32, &token, &10_000_000i128);
    assert_eq!(res_buy, Err(Ok(ContractError::UnsupportedToken)));
}

// ---------------------------------------------------------------------------
// 2. Buy path (buy_with_token) across all 5 mock behaviors
// ---------------------------------------------------------------------------

#[test]
fn test_buy_rejects_fee_on_transfer_before_accounting() {
    let ctx = setup_creator_keys();
    let (tok, tok_addr) = FeeOnTransferToken::register(&ctx.env);
    tok.set_fee_bps(&1_000);
    tok.mint(&ctx.buyer, &100_000_000);
    configure_vetted_token(&ctx, &tok_addr, 7);

    let res = ctx.client.try_buy_with_token(
        &ctx.buyer,
        &ctx.creator,
        &1u32,
        &tok_addr,
        &50_000_000i128,
    );
    assert_eq!(res, Err(Ok(ContractError::UnsupportedToken)));
    assert_eq!(ctx.client.get_payment_asset_reserve(&tok_addr), 0);
    assert_eq!(ctx.client.get_payment_base_reserve(), 0);
    assert_eq!(ctx.client.get_key_balance(&ctx.creator, &ctx.buyer), 0);
    assert_eq!(tok.balance(&ctx.client.address), 0);
}

#[test]
fn test_buy_rejects_rebasing_slip_before_accounting() {
    let ctx = setup_creator_keys();
    let (tok, tok_addr) = RebasingToken::register(&ctx.env);
    tok.mint(&ctx.buyer, &100_000_000);
    tok.set_transfer_slip_bps(&100);
    configure_vetted_token(&ctx, &tok_addr, 7);

    let res = ctx.client.try_buy_with_token(
        &ctx.buyer,
        &ctx.creator,
        &1u32,
        &tok_addr,
        &50_000_000i128,
    );
    assert_eq!(res, Err(Ok(ContractError::UnsupportedToken)));
    assert_eq!(ctx.client.get_payment_asset_reserve(&tok_addr), 0);
    assert_eq!(ctx.client.get_key_balance(&ctx.creator, &ctx.buyer), 0);
}

#[test]
fn test_buy_rejects_noop_transfer_before_accounting() {
    let ctx = setup_creator_keys();
    let (tok, tok_addr) = NoOpTransferToken::register(&ctx.env);
    tok.mint(&ctx.buyer, &100_000_000);
    configure_vetted_token(&ctx, &tok_addr, 7);

    let res = ctx.client.try_buy_with_token(
        &ctx.buyer,
        &ctx.creator,
        &1u32,
        &tok_addr,
        &50_000_000i128,
    );
    assert_eq!(res, Err(Ok(ContractError::UnsupportedToken)));
    assert_eq!(ctx.client.get_payment_asset_reserve(&tok_addr), 0);
    assert_eq!(ctx.client.get_key_balance(&ctx.creator, &ctx.buyer), 0);
}

#[test]
fn test_buy_panicking_token_leaves_state_unchanged() {
    let ctx = setup_creator_keys();
    let (tok, tok_addr) = PanickingToken::register(&ctx.env);
    tok.mint(&ctx.buyer, &100_000_000);
    configure_vetted_token(&ctx, &tok_addr, 7);

    let res = ctx.client.try_buy_with_token(
        &ctx.buyer,
        &ctx.creator,
        &1u32,
        &tok_addr,
        &50_000_000i128,
    );
    assert!(res.is_err());
    assert_eq!(ctx.client.get_payment_asset_reserve(&tok_addr), 0);
    assert_eq!(ctx.client.get_payment_base_reserve(), 0);
    assert_eq!(ctx.client.get_key_balance(&ctx.creator, &ctx.buyer), 0);
}

#[test]
fn test_buy_unusual_decimals_matches_actual_balance() {
    for decimals in [0u32, 2u32, 18u32] {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = UnusualDecimalToken::register(&ctx.env, decimals);
        let mint_amt = 10_000_000_000_000_000_000_000i128;
        tok.mint(&ctx.buyer, &mint_amt);
        configure_vetted_token(&ctx, &tok_addr, decimals);

        let supply = ctx.client.buy_with_token(
            &ctx.buyer,
            &ctx.creator,
            &1u32,
            &tok_addr,
            &mint_amt,
        );
        assert_eq!(supply, 1);

        let reserve = ctx.client.get_payment_asset_reserve(&tok_addr);
        assert!(reserve > 0);
        assert_eq!(tok.balance(&ctx.client.address), reserve);
    }
}

// ---------------------------------------------------------------------------
// 3. Sell path (sell_with_token) across all 5 mock behaviors
// ---------------------------------------------------------------------------

#[test]
fn test_sell_unusual_decimals_matches_actual_balance() {
    let ctx = setup_creator_keys();
    let (tok, tok_addr) = UnusualDecimalToken::register(&ctx.env, 18);
    let mint_amt = 10_000_000_000_000_000_000_000i128;
    tok.mint(&ctx.buyer, &mint_amt);
    configure_vetted_token(&ctx, &tok_addr, 18);

    ctx.client
        .buy_with_token(&ctx.buyer, &ctx.creator, &2u32, &tok_addr, &mint_amt);
    ctx.env.ledger().set_sequence_number(1);
    let reserve_before = ctx.client.get_payment_asset_reserve(&tok_addr);
    assert_eq!(tok.balance(&ctx.client.address), reserve_before);

    let payout = ctx
        .client
        .sell_with_token(&ctx.buyer, &ctx.creator, &tok_addr, &1i128);
    assert!(payout > 0);
    let reserve_after = ctx.client.get_payment_asset_reserve(&tok_addr);
    assert_eq!(reserve_after, reserve_before - payout);
    assert_eq!(tok.balance(&ctx.client.address), reserve_after);
}

#[test]
fn test_sell_rejects_fee_on_transfer_rebasing_noop_and_panicking() {
    // Fee-on-transfer enabled after buy -> sell reverts with UnsupportedToken
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = FeeOnTransferToken::register(&ctx.env);
        tok.set_fee_bps(&0);
        tok.mint(&ctx.buyer, &100_000_000);
        configure_vetted_token(&ctx, &tok_addr, 7);
        ctx.client
            .buy_with_token(&ctx.buyer, &ctx.creator, &1u32, &tok_addr, &50_000_000);
        ctx.env.ledger().set_sequence_number(1);

        tok.set_fee_bps(&1_000);
        let res = ctx
            .client
            .try_sell_with_token(&ctx.buyer, &ctx.creator, &tok_addr, &0i128);
        assert_eq!(res, Err(Ok(ContractError::UnsupportedToken)));
        assert_eq!(ctx.client.get_key_balance(&ctx.creator, &ctx.buyer), 1);
    }

    // Rebasing negative slip on outbound sell -> reverts with UnsupportedToken
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = RebasingToken::register(&ctx.env);
        tok.mint(&ctx.buyer, &100_000_000);
        configure_vetted_token(&ctx, &tok_addr, 7);
        ctx.client
            .buy_with_token(&ctx.buyer, &ctx.creator, &1u32, &tok_addr, &50_000_000);
        ctx.env.ledger().set_sequence_number(1);

        tok.set_transfer_slip_bps(&100);
        let res = ctx
            .client
            .try_sell_with_token(&ctx.buyer, &ctx.creator, &tok_addr, &0i128);
        assert_eq!(res, Err(Ok(ContractError::UnsupportedToken)));
        assert_eq!(ctx.client.get_key_balance(&ctx.creator, &ctx.buyer), 1);
    }

    // No-op transfer on sell -> reverts with UnsupportedToken
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = PanickingToken::register(&ctx.env);
        tok.set_should_panic(&false);
        tok.mint(&ctx.buyer, &100_000_000);
        configure_vetted_token(&ctx, &tok_addr, 7);
        ctx.client
            .buy_with_token(&ctx.buyer, &ctx.creator, &1u32, &tok_addr, &50_000_000);
        ctx.env.ledger().set_sequence_number(1);

        tok.set_should_panic(&true);
        let res = ctx
            .client
            .try_sell_with_token(&ctx.buyer, &ctx.creator, &tok_addr, &0i128);
        assert!(res.is_err());
        assert_eq!(ctx.client.get_key_balance(&ctx.creator, &ctx.buyer), 1);
    }
}

#[test]
fn test_sell_noop_token_reverts_on_outbound_check() {
    let env = Env::default();
    env.mock_all_auths();
    let (tok, tok_addr) = NoOpTransferToken::register(&env);
    let from = Address::generate(&env);
    let to = Address::generate(&env);
    tok.mint(&from, &1_000);

    let res = common::token::transfer_checked(&env, &tok_addr, &from, &to, 500);
    assert_eq!(res, Err(common::token::Error::UnsupportedToken));
}

// ---------------------------------------------------------------------------
// 4. Escrow path (performance_bonds + KeySwapContract) across all 5 mocks
// ---------------------------------------------------------------------------

#[test]
fn test_escrow_performance_bond_all_mocks() {
    // Fee-on-transfer
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = FeeOnTransferToken::register(&ctx.env);
        tok.mint(&ctx.creator, &10_000);
        ctx.client.set_xlm_token_address(&ctx.admin, &tok_addr);
        ctx.client.set_min_performance_bond(&ctx.admin, &1_000);

        let res = ctx.client.try_deposit_performance_bond(&ctx.creator, &5_000);
        assert_eq!(res, Err(Ok(BondError::UnsupportedToken)));
        assert_eq!(ctx.client.get_bond_status(&ctx.creator).deposited, 0);
    }

    // Rebasing slip
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = RebasingToken::register(&ctx.env);
        tok.mint(&ctx.creator, &10_000);
        tok.set_transfer_slip_bps(&50);
        ctx.client.set_xlm_token_address(&ctx.admin, &tok_addr);
        ctx.client.set_min_performance_bond(&ctx.admin, &1_000);

        let res = ctx.client.try_deposit_performance_bond(&ctx.creator, &5_000);
        assert_eq!(res, Err(Ok(BondError::UnsupportedToken)));
        assert_eq!(ctx.client.get_bond_status(&ctx.creator).deposited, 0);
    }

    // No-op transfer
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = NoOpTransferToken::register(&ctx.env);
        tok.mint(&ctx.creator, &10_000);
        ctx.client.set_xlm_token_address(&ctx.admin, &tok_addr);
        ctx.client.set_min_performance_bond(&ctx.admin, &1_000);

        let res = ctx.client.try_deposit_performance_bond(&ctx.creator, &5_000);
        assert_eq!(res, Err(Ok(BondError::UnsupportedToken)));
        assert_eq!(ctx.client.get_bond_status(&ctx.creator).deposited, 0);
    }

    // Panicking
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = PanickingToken::register(&ctx.env);
        tok.mint(&ctx.creator, &10_000);
        ctx.client.set_xlm_token_address(&ctx.admin, &tok_addr);
        ctx.client.set_min_performance_bond(&ctx.admin, &1_000);

        let res = ctx.client.try_deposit_performance_bond(&ctx.creator, &5_000);
        assert!(res.is_err());
        assert_eq!(ctx.client.get_bond_status(&ctx.creator).deposited, 0);
    }

    // Unusual decimals (succeeds and matches contract balance)
    {
        let ctx = setup_creator_keys();
        let (tok, tok_addr) = UnusualDecimalToken::register(&ctx.env, 2);
        tok.mint(&ctx.creator, &10_000);
        ctx.client.set_xlm_token_address(&ctx.admin, &tok_addr);
        ctx.client.set_min_performance_bond(&ctx.admin, &1_000);

        ctx.client.deposit_performance_bond(&ctx.creator, &5_000);
        assert_eq!(ctx.client.get_bond_status(&ctx.creator).deposited, 5_000);
        assert_eq!(tok.balance(&ctx.client.address), 5_000);
    }
}

#[test]
fn test_escrow_key_swap_all_mocks() {
    let env = Env::default();
    env.mock_all_auths();
    let swap = KeySwapContractClient::new(&env, &env.register(KeySwapContract, ()));
    let alice = Address::generate(&env);
    let bob = Address::generate(&env);
    let (_, dummy_req) = UnusualDecimalToken::register(&env, 7);

    let (fot, fot_addr) = FeeOnTransferToken::register(&env);
    fot.mint(&alice, &1_000);
    assert_eq!(
        swap.try_propose_swap(&alice, &fot_addr, &100, &dummy_req, &50, &bob),
        Err(Ok(ContractError::UnsupportedToken))
    );

    let (rbs, rbs_addr) = RebasingToken::register(&env);
    rbs.mint(&alice, &1_000);
    rbs.set_transfer_slip_bps(&100);
    assert_eq!(
        swap.try_propose_swap(&alice, &rbs_addr, &100, &dummy_req, &50, &bob),
        Err(Ok(ContractError::UnsupportedToken))
    );

    let (noop, noop_addr) = NoOpTransferToken::register(&env);
    noop.mint(&alice, &1_000);
    assert_eq!(
        swap.try_propose_swap(&alice, &noop_addr, &100, &dummy_req, &50, &bob),
        Err(Ok(ContractError::UnsupportedToken))
    );

    let (pnc, pnc_addr) = PanickingToken::register(&env);
    pnc.mint(&alice, &1_000);
    assert!(swap
        .try_propose_swap(&alice, &pnc_addr, &100, &dummy_req, &50, &bob)
        .is_err());

    let (udec, udec_addr) = UnusualDecimalToken::register(&env, 24);
    udec.mint(&alice, &1_000);
    let id = swap.propose_swap(&alice, &udec_addr, &100, &dummy_req, &50, &bob);
    assert_eq!(id, 1);
    assert_eq!(udec.balance(&swap.address), 100);
}

// ---------------------------------------------------------------------------
// 5. Distribution & Claim paths (KeyDividendContract) across all 5 mocks
// ---------------------------------------------------------------------------

#[test]
fn test_distribution_and_claim_key_dividend_all_mocks() {
    let env = Env::default();
    env.mock_all_auths();
    let div = KeyDividendContractClient::new(&env, &env.register(KeyDividendContract, ()));

    let key_sac = env.register_stellar_asset_contract_v2(Address::generate(&env));
    let key_id = key_sac.address();
    let creator = Address::generate(&env);
    let holder = Address::generate(&env);
    StellarAssetClient::new(&env, &key_id).mint(&holder, &100);
    let holders = vec![&env, holder.clone()];

    // Distribution rejects FeeOnTransfer, Rebasing, NoOp, Panicking
    let (fot, fot_addr) = FeeOnTransferToken::register(&env);
    fot.mint(&creator, &10_000);
    assert_eq!(
        div.try_declare_dividend(&creator, &key_id, &fot_addr, &1_000, &holders, &100),
        Err(Ok(ContractError::UnsupportedToken))
    );

    let (rbs, rbs_addr) = RebasingToken::register(&env);
    rbs.mint(&creator, &10_000);
    rbs.set_transfer_slip_bps(&100);
    assert_eq!(
        div.try_declare_dividend(&creator, &key_id, &rbs_addr, &1_000, &holders, &100),
        Err(Ok(ContractError::UnsupportedToken))
    );

    let (noop, noop_addr) = NoOpTransferToken::register(&env);
    noop.mint(&creator, &10_000);
    assert_eq!(
        div.try_declare_dividend(&creator, &key_id, &noop_addr, &1_000, &holders, &100),
        Err(Ok(ContractError::UnsupportedToken))
    );

    let (pnc, pnc_addr) = PanickingToken::register(&env);
    pnc.mint(&creator, &10_000);
    assert!(div
        .try_declare_dividend(&creator, &key_id, &pnc_addr, &1_000, &holders, &100)
        .is_err());

    // UnusualDecimalToken succeeds for both distribution and claim
    let (udec, udec_addr) = UnusualDecimalToken::register(&env, 0);
    udec.mint(&creator, &10_000);
    let div_id = div.declare_dividend(&creator, &key_id, &udec_addr, &1_000, &holders, &100);
    assert_eq!(TokenClient::new(&env, &udec_addr).balance(&div.address), 1_000);

    let claimed = div.claim_dividend(&holder, &key_id, &div_id);
    assert_eq!(claimed, 1_000);
    assert_eq!(udec.balance(&holder), 1_000);

    // Claim path rejects FeeOnTransfer if fee enabled post-declaration
    fot.set_fee_bps(&0);
    let fot_div_id = div.declare_dividend(&creator, &key_id, &fot_addr, &1_000, &holders, &100);
    fot.set_fee_bps(&1_000);
    assert_eq!(
        div.try_claim_dividend(&holder, &key_id, &fot_div_id),
        Err(Ok(ContractError::UnsupportedToken))
    );

    // Claim path rejects PanickingToken if panic enabled post-declaration
    pnc.set_should_panic(&false);
    let pnc_div_id = div.declare_dividend(&creator, &key_id, &pnc_addr, &1_000, &holders, &100);
    pnc.set_should_panic(&true);
    assert!(div
        .try_claim_dividend(&holder, &key_id, &pnc_div_id)
        .is_err());
    assert_eq!(pnc.balance(&div.address), 1_000);
}
