//! Task 2 spec tests (docs/SPEC.md R9 to R11): Oracle external plugin that blocks transfers
//! outside 09:00 to 17:00 UTC, a permissionless crank with a boundary reward, and transfer_nft.
mod common;

use {
    anchor_lang::{
        prelude::Pubkey,
        solana_program::{instruction::Instruction, system_program},
        InstructionData, ToAccountMetas,
    },
    common::*,
    mpl_core::types::ValidationResultsOffset,
    solana_signer::Signer,
};

const HOUR: i64 = 3_600;
/// Midnight UTC of the day that contains T0.
const D: i64 = T0 - T0 % DAY;
const REWARD: u64 = 100_000;
const FUNDING: u64 = 10_000_000;

// Encoding of ExternalValidationResult: Approved 0, Rejected 1, Pass 2.
const REJECTED: u8 = 1;
const PASS: u8 = 2;

fn oracle_pdas(c: &Coll) -> (Pubkey, Pubkey) {
    let pid = core_staking::ID;
    let oracle = Pubkey::find_program_address(&[b"oracle", c.collection.as_ref()], &pid).0;
    let vault = Pubkey::find_program_address(&[b"crank_vault", c.collection.as_ref()], &pid).0;
    (oracle, vault)
}

fn init_oracle_ix(signer: &Pubkey, c: &Coll, funding: u64) -> Instruction {
    let (oracle, vault) = oracle_pdas(c);
    Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::InitOracle { crank_reward: REWARD, vault_funding: funding }.data(),
        core_staking::accounts::InitOracle {
            admin: *signer,
            collection: c.collection,
            update_authority: c.ua,
            config: c.config,
            oracle,
            crank_vault: vault,
            mpl_core_program: mpl_core::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn crank_ix(cranker: &Pubkey, c: &Coll) -> Instruction {
    let (oracle, vault) = oracle_pdas(c);
    Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::CrankOracle {}.data(),
        core_staking::accounts::CrankOracle {
            cranker: *cranker,
            collection: c.collection,
            oracle,
            crank_vault: vault,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn transfer_ix(owner: &Pubkey, asset: &Pubkey, new_owner: &Pubkey, c: &Coll) -> Instruction {
    let (oracle, _) = oracle_pdas(c);
    Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::TransferNft {}.data(),
        core_staking::accounts::TransferNft {
            owner: *owner,
            asset: *asset,
            collection: c.collection,
            new_owner: *new_owner,
            oracle,
            mpl_core_program: mpl_core::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// World with the Oracle added at time `t` (time of day decides the initial state).
fn oracle_world_at(t: i64) -> World {
    let mut w = world();
    w.set_time(t);
    let admin = w.admin.insecure_clone();
    let ix = init_oracle_ix(&admin.pubkey(), &w.c, FUNDING);
    w.run(ix, &admin).expect("init_oracle");
    w
}

fn oracle_bytes(w: &World) -> Vec<u8> {
    let (oracle, _) = oracle_pdas(&w.c);
    w.svm.get_account(&oracle).unwrap().data[8..13].to_vec()
}

fn transfer_state(w: &World) -> u8 {
    oracle_bytes(w)[2]
}

/// Cranks as `other`; returns the lamports the cranker gained net of the 5,000 fee.
fn crank(w: &mut World) -> u64 {
    let other = w.other.insecure_clone();
    let before = w.svm.get_balance(&other.pubkey()).unwrap();
    let ix = crank_ix(&other.pubkey(), &w.c);
    w.run(ix, &other).expect("crank never fails for timing");
    w.svm.get_balance(&other.pubkey()).unwrap() + 5_000 - before
}

/// The failure must come from the Core program (its oracle / freeze check), not from our
/// account constraints.
fn assert_rejected_by_core(res: Result<u64, String>) {
    let e = res.expect_err("Core must reject");
    assert!(
        e.contains("Program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d failed"),
        "expected a Core rejection, got:\n{e}"
    );
}

fn transfer(w: &mut World, asset: &Pubkey) -> Result<u64, String> {
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    let ix = transfer_ix(&user.pubkey(), asset, &other, &w.c);
    w.run(ix, &user)
}

// ---------- R9 init_oracle ----------

#[test]
fn r9_init_oracle_adds_transfer_oracle_adapter_and_state_for_the_hour() {
    let w = oracle_world_at(D + 8 * HOUR);
    let (oracle, vault) = oracle_pdas(&w.c);
    let col = w.collection(&w.c);
    let oracles = &col.external_plugin_adapter_list.oracles;
    assert_eq!(oracles.len(), 1);
    assert_eq!(oracles[0].base_address, oracle);
    assert_eq!(oracles[0].results_offset, ValidationResultsOffset::Anchor);
    // V1 tag, create Pass, transfer Rejected (08:00 is closed), burn Pass, update Pass
    assert_eq!(oracle_bytes(&w), vec![1, PASS, REJECTED, PASS, PASS]);
    assert_eq!(w.svm.get_balance(&vault).unwrap(), FUNDING);
}

#[test]
fn r9_init_oracle_inside_hours_starts_with_pass() {
    let w = oracle_world_at(D + 10 * HOUR);
    assert_eq!(transfer_state(&w), PASS);
}

#[test]
fn r9_non_admin_cannot_init_oracle_fails_has_one() {
    let mut w = world();
    let user = w.user.insecure_clone();
    let ix = init_oracle_ix(&user.pubkey(), &w.c, FUNDING);
    assert_custom(w.run(ix, &user), 2001);
}

#[test]
fn r9_second_init_oracle_fails() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    let admin = w.admin.insecure_clone();
    let ix = init_oracle_ix(&admin.pubkey(), &w.c, FUNDING);
    assert!(w.run(ix, &admin).is_err());
}

// ---------- R10 crank_oracle ----------

#[test]
fn r10_crank_at_0901_opens_transfers_and_pays_the_reward() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR + 60);
    assert_eq!(crank(&mut w), REWARD);
    assert_eq!(transfer_state(&w), PASS);
    let (_, vault) = oracle_pdas(&w.c);
    assert_eq!(w.svm.get_balance(&vault).unwrap(), FUNDING - REWARD);
}

#[test]
fn r10_crank_at_1702_closes_transfers_and_pays_the_reward() {
    let mut w = oracle_world_at(D + 10 * HOUR);
    w.set_time(D + 17 * HOUR + 120);
    assert_eq!(crank(&mut w), REWARD);
    assert_eq!(transfer_state(&w), REJECTED);
}

#[test]
fn r10_second_crank_right_after_a_paid_one_gets_nothing() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR + 60);
    assert_eq!(crank(&mut w), REWARD);
    w.set_time(D + 9 * HOUR + 61);
    assert_eq!(crank(&mut w), 0);
    assert_eq!(transfer_state(&w), PASS);
}

#[test]
fn r10_crank_at_noon_when_already_open_changes_nothing_and_pays_nothing() {
    let mut w = oracle_world_at(D + 10 * HOUR);
    w.set_time(D + 12 * HOUR);
    assert_eq!(crank(&mut w), 0);
    assert_eq!(transfer_state(&w), PASS);
}

#[test]
fn r10_stale_state_fixed_outside_the_window_pays_nothing() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 11 * HOUR);
    assert_eq!(crank(&mut w), 0);
    assert_eq!(transfer_state(&w), PASS, "state is still fixed");
}

#[test]
fn r10_no_payout_when_the_vault_would_drop_below_rent_exempt() {
    let mut w = world();
    w.set_time(D + 8 * HOUR);
    let admin = w.admin.insecure_clone();
    let low = w.svm.minimum_balance_for_rent_exemption(0) + REWARD - 1;
    let ix = init_oracle_ix(&admin.pubkey(), &w.c, low);
    w.run(ix, &admin).expect("init_oracle");
    w.set_time(D + 9 * HOUR + 60);
    assert_eq!(crank(&mut w), 0);
    assert_eq!(transfer_state(&w), PASS, "state still flips");
    let (_, vault) = oracle_pdas(&w.c);
    assert_eq!(w.svm.get_balance(&vault).unwrap(), low);
}

// ---------- R11 transfer_nft ----------

#[test]
fn r11_transfer_inside_hours_succeeds() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    let asset = w.mint_for_user();
    w.set_time(D + 9 * HOUR + 60);
    crank(&mut w);
    let cu = transfer(&mut w, &asset).expect("transfer inside hours");
    println!("transfer_nft compute units: {cu}");
    assert_eq!(w.asset(&asset).base.owner, w.other.pubkey());
}

#[test]
fn r11_transfer_outside_hours_is_rejected_by_core() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    let asset = w.mint_for_user();
    let res = transfer(&mut w, &asset);
    println!("transfer outside hours: {}", res.as_ref().unwrap_err().lines().next().unwrap());
    assert_rejected_by_core(res);
    assert_eq!(w.asset(&asset).base.owner, w.user.pubkey());
}

#[test]
fn r11_staked_nft_cannot_be_transferred_even_inside_hours() {
    let mut w = oracle_world_at(D + 10 * HOUR);
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    w.stake(&user, &asset).unwrap();
    assert_rejected_by_core(transfer(&mut w, &asset));
    assert_eq!(w.asset(&asset).base.owner, user.pubkey());
}

#[test]
fn r11_direct_core_transfer_without_the_oracle_account_fails() {
    let mut w = oracle_world_at(D + 10 * HOUR);
    let asset = w.mint_for_user();
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    let res = w.core_transfer(&user, &asset, &other);
    println!("direct transfer without oracle: {}", res.as_ref().unwrap_err().lines().next().unwrap());
    assert_rejected_by_core(res);
    assert_eq!(w.asset(&asset).base.owner, user.pubkey());
}

#[test]
fn r11_task1_flows_still_work_with_the_oracle_inside_and_outside_hours() {
    let mut w = oracle_world_at(D + 20 * HOUR); // closed
    let user = w.user.insecure_clone();
    let a = w.mint_for_user();
    w.stake(&user, &a).expect("stake while closed");
    w.set_time(D + 2 * DAY + 20 * HOUR);
    w.act(Action::Claim, &user, &a).expect("claim while closed");
    w.act(Action::Unstake, &user, &a).expect("unstake while closed");
    let b = w.mint_for_user();
    w.set_time(D + 3 * DAY + 10 * HOUR); // open
    w.stake(&user, &b).expect("stake while open");
    w.act(Action::Burn, &user, &b).expect("burn while open");
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 20 * ONE + BURN_BONUS);
}
