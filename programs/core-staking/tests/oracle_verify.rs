//! Task 2 VERIFY: adversarial tests for the Oracle (window edges, substitution, farming,
//! bypassing the program). tests/oracle.rs (the spec tests) is not touched.
mod common;

use {
    anchor_lang::{
        prelude::Pubkey,
        solana_program::{instruction::Instruction, system_program},
        InstructionData, ToAccountMetas,
    },
    common::*,
    mpl_core::{instructions::RemoveCollectionExternalPluginAdapterV1Builder, types::ExternalPluginAdapterKey},
    solana_keypair::Keypair,
    solana_signer::Signer,
};

const HOUR: i64 = 3_600;
const D: i64 = T0 - T0 % DAY;
const REWARD: u64 = 100_000;
const FUNDING: u64 = 10_000_000;
const REJECTED: u8 = 1;
const PASS: u8 = 2;

fn oracle_pdas(c: &Coll) -> (Pubkey, Pubkey) {
    let pid = core_staking::ID;
    (
        Pubkey::find_program_address(&[b"oracle", c.collection.as_ref()], &pid).0,
        Pubkey::find_program_address(&[b"crank_vault", c.collection.as_ref()], &pid).0,
    )
}

fn init_oracle(w: &mut World, c: &Coll) {
    let admin = w.admin.insecure_clone();
    let (oracle, vault) = oracle_pdas(c);
    let ix = Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::InitOracle { crank_reward: REWARD, vault_funding: FUNDING }.data(),
        core_staking::accounts::InitOracle {
            admin: admin.pubkey(),
            collection: c.collection,
            update_authority: c.ua,
            config: c.config,
            oracle,
            crank_vault: vault,
            mpl_core_program: mpl_core::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    w.run(ix, &admin).expect("init_oracle");
}

fn crank_ix(cranker: &Pubkey, c: &Coll) -> Instruction {
    let (oracle, vault) = oracle_pdas(c);
    Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::CrankOracle {}.data(),
        core_staking::accounts::CrankOracle { cranker: *cranker, collection: c.collection, oracle, crank_vault: vault, system_program: system_program::ID }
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

fn oracle_world_at(t: i64) -> World {
    let mut w = world();
    w.set_time(t);
    let c = w.c;
    init_oracle(&mut w, &c);
    w
}

fn state(w: &World) -> u8 {
    w.svm.get_account(&oracle_pdas(&w.c).0).unwrap().data[10]
}

/// Crank by a fresh wallet; returns the net lamports it gained (fee added back).
fn crank_by_new_wallet(w: &mut World) -> u64 {
    let k = Keypair::new();
    w.svm.airdrop(&k.pubkey(), 1_000_000_000).unwrap();
    let ix = crank_ix(&k.pubkey(), &w.c);
    w.run(ix, &k).expect("crank");
    w.svm.get_balance(&k.pubkey()).unwrap() + 5_000 - 1_000_000_000
}

fn swap_key(ix: &mut Instruction, from: Pubkey, to: Pubkey) {
    for m in ix.accounts.iter_mut().filter(|m| m.pubkey == from) {
        m.pubkey = to;
    }
}

// ---------- window and hour edges ----------

#[test]
fn ov_open_edge_0900_00_pays_and_opens() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR);
    assert_eq!(crank_by_new_wallet(&mut w), REWARD);
    assert_eq!(state(&w), PASS);
}

#[test]
fn ov_last_second_of_window_pays_first_second_after_does_not() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR + 299);
    assert_eq!(crank_by_new_wallet(&mut w), REWARD);

    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR + 300);
    assert_eq!(crank_by_new_wallet(&mut w), 0, "window is [09:00, 09:05)");
    assert_eq!(state(&w), PASS, "state still fixed");
}

#[test]
fn ov_one_second_before_open_nothing_changes() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR - 1);
    assert_eq!(crank_by_new_wallet(&mut w), 0);
    assert_eq!(state(&w), REJECTED);
}

#[test]
fn ov_close_edge_1659_59_open_1700_00_closed() {
    let mut w = oracle_world_at(D + 16 * HOUR);
    w.set_time(D + 17 * HOUR - 1);
    assert_eq!(crank_by_new_wallet(&mut w), 0);
    assert_eq!(state(&w), PASS);
    w.set_time(D + 17 * HOUR);
    assert_eq!(crank_by_new_wallet(&mut w), REWARD);
    assert_eq!(state(&w), REJECTED);
}

#[test]
fn ov_many_crankers_in_one_window_only_the_first_is_paid() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR + 10);
    let paid: Vec<u64> = (0..5).map(|_| crank_by_new_wallet(&mut w)).collect();
    assert_eq!(paid, vec![REWARD, 0, 0, 0, 0]);
}

#[test]
fn ov_rewards_follow_the_clock_over_two_days() {
    // Boundaries: day1 09:00 open, day1 17:00 close, day2 09:00 open = 3 paid cranks.
    let mut w = oracle_world_at(D + 8 * HOUR);
    let mut total = 0;
    for t in [D + 9 * HOUR + 1, D + 12 * HOUR, D + 17 * HOUR + 1, D + 20 * HOUR, D + DAY + 9 * HOUR + 1] {
        w.set_time(t);
        total += crank_by_new_wallet(&mut w);
    }
    assert_eq!(total, 3 * REWARD);
    let (_, vault) = oracle_pdas(&w.c);
    assert_eq!(w.svm.get_balance(&vault).unwrap(), FUNDING - 3 * REWARD);
}

// ---------- substitution ----------

#[test]
fn ov_transfer_with_another_collections_oracle_fails_seeds() {
    let mut w = oracle_world_at(D + 10 * HOUR);
    let admin = w.admin.insecure_clone();
    let c2 = init_collection(&mut w.svm, &admin).unwrap();
    init_oracle(&mut w, &c2); // c2's oracle also says Pass
    let asset = w.mint_for_user();
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    let mut ix = transfer_ix(&user.pubkey(), &asset, &other, &w.c);
    swap_key(&mut ix, oracle_pdas(&w.c).0, oracle_pdas(&c2).0);
    assert_custom(w.run(ix, &user), 2006);
}

#[test]
fn ov_crank_with_another_collections_vault_fails_seeds() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    let admin = w.admin.insecure_clone();
    let c2 = init_collection(&mut w.svm, &admin).unwrap();
    init_oracle(&mut w, &c2);
    w.set_time(D + 9 * HOUR + 1);
    let other = w.other.insecure_clone();
    let mut ix = crank_ix(&other.pubkey(), &w.c);
    swap_key(&mut ix, oracle_pdas(&w.c).1, oracle_pdas(&c2).1);
    assert_custom(w.run(ix, &other), 2006);
}

#[test]
fn ov_crank_on_a_collection_without_oracle_fails() {
    let mut w = world();
    let other = w.other.insecure_clone();
    let ix = crank_ix(&other.pubkey(), &w.c.clone());
    assert_custom(w.run(ix, &other), 3012);
}

// ---------- bypassing the program ----------

#[test]
fn ov_non_owner_cannot_move_someone_elses_nft_inside_hours() {
    let mut w = oracle_world_at(D + 10 * HOUR);
    let asset = w.mint_for_user();
    let other = w.other.insecure_clone();
    let ix = transfer_ix(&other.pubkey(), &asset, &other.pubkey(), &w.c);
    let e = w.run(ix, &other).expect_err("only the owner can transfer");
    assert!(e.contains("Program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d failed"), "{e}");
    assert_eq!(w.asset(&asset).base.owner, w.user.pubkey());
}

#[test]
fn ov_admin_cannot_remove_the_oracle_directly_through_core() {
    let mut w = oracle_world_at(D + 20 * HOUR);
    let admin = w.admin.insecure_clone();
    let ix = RemoveCollectionExternalPluginAdapterV1Builder::new()
        .collection(w.c.collection)
        .payer(admin.pubkey())
        .key(ExternalPluginAdapterKey::Oracle(oracle_pdas(&w.c).0))
        .instruction();
    let e = w.run(ix, &admin).expect_err("only the PDA (update authority) could");
    println!("admin removes oracle: {}", e.lines().next().unwrap());
    assert_eq!(w.collection(&w.c).external_plugin_adapter_list.oracles.len(), 1);
}

#[test]
fn ov_transfer_reopens_after_close_then_open_again() {
    // closed -> blocked; crank at next 09:01 -> allowed.
    let mut w = oracle_world_at(D + 18 * HOUR);
    let asset = w.mint_for_user();
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    let ix = transfer_ix(&user.pubkey(), &asset, &other, &w.c);
    assert!(w.run(ix.clone(), &user).is_err());
    w.set_time(D + DAY + 9 * HOUR + 60);
    crank_by_new_wallet(&mut w);
    w.run(ix, &user).expect("open again");
    assert_eq!(w.asset(&asset).base.owner, other);
}

#[test]
fn ov_stale_pass_state_still_lets_transfers_through_until_cranked() {
    // Documented limitation: the Oracle reflects the LAST crank, not the clock. Opened at
    // 10:00 and nobody cranks at 17:00: a transfer at 18:00 still passes.
    let mut w = oracle_world_at(D + 10 * HOUR);
    let asset = w.mint_for_user();
    w.set_time(D + 18 * HOUR);
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    let ix = transfer_ix(&user.pubkey(), &asset, &other, &w.c);
    w.run(ix, &user).expect("stale Pass lets it through");
    // After a crank the hours are enforced again.
    let asset2 = w.mint_for_user();
    crank_by_new_wallet(&mut w);
    assert_eq!(state(&w), REJECTED);
    let ix = transfer_ix(&user.pubkey(), &asset2, &other, &w.c);
    assert!(w.run(ix, &user).is_err());
}

// ---------- review follow-ups ----------

fn user_transfer(w: &mut World, asset: &Pubkey) -> Result<u64, String> {
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    let ix = transfer_ix(&user.pubkey(), asset, &other, &w.c);
    w.run(ix, &user)
}

#[test]
fn ov_outside_hours_rejection_is_core_invalid_authority_9() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    let asset = w.mint_for_user();
    assert_custom(user_transfer(&mut w, &asset), 9);
}

#[test]
fn ov_direct_transfer_without_oracle_is_core_missing_account_34() {
    let mut w = oracle_world_at(D + 10 * HOUR);
    let asset = w.mint_for_user();
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    assert_custom(w.core_transfer(&user, &asset, &other), 34);
}

#[test]
fn ov_staked_transfer_inside_hours_is_rejected_by_the_freeze_9() {
    let mut w = oracle_world_at(D + 10 * HOUR); // oracle says Pass
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    w.stake(&user, &asset).unwrap();
    assert_custom(user_transfer(&mut w, &asset), 9);
}

#[test]
fn ov_adapter_checks_transfer_only_with_can_reject_and_update_authority() {
    use mpl_core::{
        accounts::{BaseCollectionV1, PluginHeaderV1, PluginRegistryV1},
        types::{ExternalPluginAdapterType, HookableLifecycleEvent, PluginAuthority},
        DataBlob,
    };
    let w = oracle_world_at(D + 8 * HOUR);
    let data = w.svm.get_account(&w.c.collection).unwrap().data;
    let base = BaseCollectionV1::from_bytes(&data).unwrap();
    let header = PluginHeaderV1::from_bytes(&data[base.len()..]).unwrap();
    let registry = PluginRegistryV1::from_bytes(&data[header.plugin_registry_offset as usize..]).unwrap();
    assert_eq!(registry.external_registry.len(), 1);
    let rec = &registry.external_registry[0];
    assert_eq!(rec.plugin_type, ExternalPluginAdapterType::Oracle);
    assert_eq!(rec.authority, PluginAuthority::UpdateAuthority);
    let checks = rec.lifecycle_checks.as_ref().expect("lifecycle checks");
    assert_eq!(checks.len(), 1, "Transfer only");
    assert_eq!(checks[0].0, HookableLifecycleEvent::Transfer);
    assert_eq!(checks[0].1.flags, 0x4, "CAN_REJECT only");
}

#[test]
fn ov_second_init_oracle_fails_already_in_use() {
    let mut w = oracle_world_at(D + 8 * HOUR);
    let c = w.c;
    let admin = w.admin.insecure_clone();
    let (oracle, vault) = oracle_pdas(&c);
    let ix = Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::InitOracle { crank_reward: REWARD, vault_funding: FUNDING }.data(),
        core_staking::accounts::InitOracle {
            admin: admin.pubkey(),
            collection: c.collection,
            update_authority: c.ua,
            config: c.config,
            oracle,
            crank_vault: vault,
            mpl_core_program: mpl_core::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    let e = w.run(ix, &admin).unwrap_err();
    assert!(e.contains("already in use"), "{e}");
}

#[test]
fn ov_vault_funding_below_rent_fails_6011() {
    let mut w = world();
    w.set_time(D + 8 * HOUR);
    let c = w.c;
    let admin = w.admin.insecure_clone();
    let (oracle, vault) = oracle_pdas(&c);
    let ix = Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::InitOracle { crank_reward: REWARD, vault_funding: 1_000 }.data(),
        core_staking::accounts::InitOracle {
            admin: admin.pubkey(),
            collection: c.collection,
            update_authority: c.ua,
            config: c.config,
            oracle,
            crank_vault: vault,
            mpl_core_program: mpl_core::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    assert_custom(w.run(ix, &admin), 6011);
}

#[test]
fn ov_empty_cranker_wallet_below_rent_is_not_paid_and_crank_still_succeeds() {
    // The cranker signs but someone else pays the fee; reward (100,000) < rent minimum.
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR + 30);
    let fee_payer = w.other.insecure_clone();
    let empty = Keypair::new();
    let ix = crank_ix(&empty.pubkey(), &w.c);
    send(&mut w.svm, &[ix], &[&fee_payer, &empty]).expect("crank must not fail");
    assert_eq!(state(&w), PASS);
    assert_eq!(w.svm.get_balance(&empty.pubkey()).unwrap_or(0), 0, "no payout to a wallet that would stay below rent");
}

#[test]
fn ov_crank_at_1702_after_a_full_open_day_closes_and_pays() {
    // Opened by a crank at 09:01, nobody touches it all day, 17:02 closes.
    let mut w = oracle_world_at(D + 8 * HOUR);
    w.set_time(D + 9 * HOUR + 60);
    assert_eq!(crank_by_new_wallet(&mut w), REWARD);
    w.set_time(D + 17 * HOUR + 120);
    assert_eq!(crank_by_new_wallet(&mut w), REWARD);
    assert_eq!(state(&w), REJECTED);
}

#[test]
fn ov_every_task1_flow_works_inside_and_outside_hours() {
    for t in [D + DAY + 10 * HOUR, D + DAY + 20 * HOUR] {
        let mut w = oracle_world_at(t);
        let user = w.user.insecure_clone();
        let a = w.mint_for_user();
        w.stake(&user, &a).expect("stake");
        w.set_time(t + 2 * DAY);
        w.act(Action::Claim, &user, &a).expect("claim");
        w.act(Action::Unstake, &user, &a).expect("unstake");
        let b = w.mint_for_user();
        w.stake(&user, &b).expect("stake 2");
        w.act(Action::Burn, &user, &b).expect("burn");
        assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
        assert_eq!(w.rewards(&user.pubkey(), &w.c), 20 * ONE + BURN_BONUS);
    }
}
