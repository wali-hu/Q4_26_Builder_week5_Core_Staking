//! One test per SPEC rule case (docs/SPEC.md). Test names start with the rule number.
mod common;

use {
    anchor_lang::prelude::Pubkey,
    common::*,
    mpl_core::types::UpdateAuthority,
    mpl_core::AuthorityType,
    solana_keypair::Keypair,
    solana_signer::Signer,
};

// Custom error codes (errors.rs): InvalidAsset 6000, InvalidOwner 6001, InvalidCollection 6002,
// AlreadyStaked 6003, NotStaked 6004, FreezePeriodNotElapsed 6005, NothingToClaim 6006,
// Underflow 6009. Anchor: ConstraintHasOne 2001, ConstraintSeeds 2006, ConstraintAddress 2012.

/// Second staking collection in the same SVM, created by the same admin.
fn second_collection(w: &mut World) -> Coll {
    let admin = w.admin.insecure_clone();
    init_collection(&mut w.svm, &admin).unwrap()
}

/// Mint for user and stake at the current time.
fn staked_asset(w: &mut World) -> Pubkey {
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    w.stake(&user, &asset).expect("stake");
    asset
}

// ---------- R1 initialize ----------

#[test]
fn r1_initialize_creates_collection_counter_config_and_mint() {
    let w = world();
    let col = w.collection(&w.c);
    assert_eq!(col.base.update_authority, w.c.ua, "collection UA is the PDA");
    let attrs = col.plugin_list.attributes.as_ref().expect("collection Attributes plugin");
    assert_eq!(attrs.base.authority.authority_type, AuthorityType::UpdateAuthority);
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));

    let cfg = w.config(&w.c);
    assert_eq!(cfg.admin, w.admin.pubkey());
    assert_eq!(cfg.points_per_day, POINTS_PER_DAY);
    assert_eq!(cfg.freeze_period_days, FREEZE_DAYS);
    assert_eq!(cfg.burn_bonus, BURN_BONUS);

    // SPL Mint layout: mint_authority COption (4 + 32), supply u64 @36, decimals @44, freeze COption @46.
    let mint = w.svm.get_account(&w.c.mint).unwrap().data;
    assert_eq!(&mint[0..4], &[1, 0, 0, 0]);
    assert_eq!(Pubkey::try_from(&mint[4..36]).unwrap(), w.c.config, "mint authority = config");
    assert_eq!(u64::from_le_bytes(mint[36..44].try_into().unwrap()), 0);
    assert_eq!(mint[44], 6);
    assert_eq!(&mint[46..50], &[0, 0, 0, 0], "no freeze authority");
}

#[test]
fn r1_initialize_twice_for_same_collection_fails() {
    let mut w = world();
    let admin = w.admin.insecure_clone();
    let kp = Keypair::new();
    send(&mut w.svm, &[initialize_ix(&admin.pubkey(), &kp.pubkey())], &[&admin, &kp]).expect("first");
    let again = send(&mut w.svm, &[initialize_ix(&admin.pubkey(), &kp.pubkey())], &[&admin, &kp]);
    println!("second initialize error: {}", again.as_ref().err().and_then(|e| e.lines().next()).unwrap_or(""));
    assert!(again.is_err());
}

// ---------- R2 mint_nft ----------

#[test]
fn r2_admin_mints_asset_into_collection_for_user() {
    let mut w = world();
    let asset = w.mint_for_user();
    let a = w.asset(&asset);
    assert_eq!(a.base.owner, w.user.pubkey());
    assert_eq!(a.base.update_authority, UpdateAuthority::Collection(w.c.collection));
}

#[test]
fn r2_non_admin_cannot_mint_fails_has_one() {
    let mut w = world();
    let (user, c) = (w.user.insecure_clone(), w.c);
    assert_custom(w.try_mint(&user, &user.pubkey(), &c), 2001);
}

// ---------- R3 stake ----------

#[test]
fn r3_stake_adds_attributes_freeze_and_burn_delegate_and_counts() {
    let mut w = world();
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    let cu = w.stake(&user, &asset).expect("stake");
    println!("stake compute units: {cu}");

    let a = w.asset(&asset);
    let attrs = a.plugin_list.attributes.as_ref().expect("asset Attributes");
    assert_eq!(attrs.base.authority.authority_type, AuthorityType::UpdateAuthority);
    assert_eq!(w.stake_attr(&asset, "staked").as_deref(), Some("true"));
    assert_eq!(w.stake_attr(&asset, "staked_at"), Some(T0.to_string()));
    assert_eq!(w.stake_attr(&asset, "last_claimed"), Some(T0.to_string()));

    let freeze = a.plugin_list.freeze_delegate.as_ref().expect("FreezeDelegate");
    assert!(freeze.freeze_delegate.frozen);
    assert_eq!(freeze.base.authority.authority_type, AuthorityType::UpdateAuthority);
    let burn = a.plugin_list.burn_delegate.as_ref().expect("BurnDelegate");
    assert_eq!(burn.base.authority.authority_type, AuthorityType::UpdateAuthority);

    assert_eq!(w.total_staked(&w.c).as_deref(), Some("1"));
}

#[test]
fn r3_staked_asset_cannot_be_transferred_directly() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    assert!(w.core_transfer(&user, &asset, &other).is_err(), "frozen asset must not move");
    assert_eq!(w.asset(&asset).base.owner, user.pubkey());
}

#[test]
fn r3_new_owner_can_stake_after_unstake_and_transfer() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let (user, other) = (w.user.insecure_clone(), w.other.insecure_clone());
    w.set_time(T0 + 2 * DAY);
    w.act(Action::Unstake, &user, &asset).expect("unstake");
    w.core_transfer(&user, &asset, &other.pubkey()).expect("transfer after unstake");
    w.stake(&other, &asset).expect("new owner stakes");
    assert_eq!(w.asset(&asset).base.owner, other.pubkey());
    assert_eq!(w.stake_attr(&asset, "staked").as_deref(), Some("true"));
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("1"));
}

#[test]
fn r3_non_owner_cannot_stake_fails_invalid_owner() {
    let mut w = world();
    let asset = w.mint_for_user();
    let other = w.other.insecure_clone();
    assert_custom(w.stake(&other, &asset), 6001);
}

#[test]
fn r3_asset_from_another_collection_fails_invalid_collection() {
    let mut w = world();
    let c2 = second_collection(&mut w);
    let (admin, user) = (w.admin.insecure_clone(), w.user.insecure_clone());
    let foreign = w.try_mint(&admin, &user.pubkey(), &c2).unwrap();
    assert_custom(w.stake(&user, &foreign), 6002); // accounts of collection A, asset of B
}

#[test]
fn r3_wrong_collection_account_fails_invalid_collection() {
    let mut w = world();
    let c2 = second_collection(&mut w);
    let asset = w.mint_for_user(); // in collection A
    let user = w.user.insecure_clone();
    let ix = w.stake_ix(&user.pubkey(), &asset, &c2); // collection B accounts
    assert_custom(w.run(ix, &user), 6002);
}

#[test]
fn r3_double_stake_fails_already_staked() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    assert_custom(w.stake(&user, &asset), 6003);
}

// ---------- R4 claim_rewards ----------

#[test]
fn r4_claim_after_3_5_days_pays_30_and_keeps_asset_staked_and_frozen() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 3 * DAY + DAY / 2);
    let cu = w.act(Action::Claim, &user, &asset).expect("claim");
    println!("claim_rewards compute units: {cu}");
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 30 * ONE);
    assert_eq!(w.stake_attr(&asset, "staked").as_deref(), Some("true"));
    assert_eq!(w.stake_attr(&asset, "last_claimed"), Some((T0 + 3 * DAY).to_string()));
    assert!(w.asset(&asset).plugin_list.freeze_delegate.as_ref().unwrap().freeze_delegate.frozen);
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("1"));
}

#[test]
fn r4_leftover_half_day_carries_over_to_next_claim() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 3 * DAY + DAY / 2);
    w.act(Action::Claim, &user, &asset).unwrap();
    w.set_time(T0 + 4 * DAY);
    w.act(Action::Claim, &user, &asset).expect("second claim after the half day");
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 40 * ONE);
}

#[test]
fn r4_double_claim_fails_nothing_to_claim() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 3 * DAY + DAY / 2);
    w.act(Action::Claim, &user, &asset).unwrap();
    assert_custom(w.act(Action::Claim, &user, &asset), 6006);
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 30 * ONE);
}

#[test]
fn r4_claim_before_one_full_day_fails_nothing_to_claim() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + DAY - 1);
    assert_custom(w.act(Action::Claim, &user, &asset), 6006);
}

#[test]
fn r4_non_owner_claim_fails_invalid_owner() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let other = w.other.insecure_clone();
    w.set_time(T0 + 2 * DAY);
    assert_custom(w.act(Action::Claim, &other, &asset), 6001);
}

#[test]
fn r4_claim_on_never_staked_asset_fails_not_staked() {
    let mut w = world();
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    w.set_time(T0 + 2 * DAY);
    assert_custom(w.act(Action::Claim, &user, &asset), 6004);
}

#[test]
fn r4_claim_after_unstake_fails_not_staked() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 2 * DAY);
    w.act(Action::Unstake, &user, &asset).unwrap();
    w.set_time(T0 + 5 * DAY);
    assert_custom(w.act(Action::Claim, &user, &asset), 6004);
}

#[test]
fn r4_claim_with_wrong_collection_fails_invalid_collection() {
    let mut w = world();
    let c2 = second_collection(&mut w);
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 2 * DAY);
    let ix = w.action_ix(Action::Claim, &user.pubkey(), &asset, &c2);
    assert_custom(w.run(ix, &user), 6002);
}

// ---------- R5 unstake ----------

#[test]
fn r5_unstake_after_freeze_period_pays_removes_plugins_and_decrements() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 2 * DAY);
    let cu = w.act(Action::Unstake, &user, &asset).expect("unstake");
    println!("unstake compute units: {cu}");
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 20 * ONE);
    let a = w.asset(&asset);
    assert!(a.plugin_list.freeze_delegate.is_none(), "FreezeDelegate removed");
    assert!(a.plugin_list.burn_delegate.is_none(), "BurnDelegate removed");
    assert_eq!(w.stake_attr(&asset, "staked").as_deref(), Some("false"));
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
    let other = w.other.pubkey();
    w.core_transfer(&user, &asset, &other).expect("owner can transfer after unstake");
}

#[test]
fn r5_unstake_before_freeze_period_fails() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 2 * DAY - 1);
    assert_custom(w.act(Action::Unstake, &user, &asset), 6005);
}

#[test]
fn r5_non_owner_unstake_fails_invalid_owner() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let other = w.other.insecure_clone();
    w.set_time(T0 + 3 * DAY);
    assert_custom(w.act(Action::Unstake, &other, &asset), 6001);
}

#[test]
fn r5_unstake_twice_fails_not_staked() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 3 * DAY);
    w.act(Action::Unstake, &user, &asset).unwrap();
    assert_custom(w.act(Action::Unstake, &user, &asset), 6004);
}

// ---------- R6 burn_staked_nft ----------

#[test]
fn r6_burn_pays_pending_plus_bonus_and_destroys_asset() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + DAY);
    let cu = w.act(Action::Burn, &user, &asset).expect("burn");
    println!("burn_staked_nft compute units: {cu}");
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 10 * ONE + BURN_BONUS);
    assert_eq!(w.asset_len(&asset), 1, "Core leaves a 1-byte account");
    assert_eq!(w.svm.get_account(&asset).unwrap().data[0], 0, "Key::Uninitialized");
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
}

#[test]
fn r6_non_owner_burn_fails_invalid_owner() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let other = w.other.insecure_clone();
    assert_custom(w.act(Action::Burn, &other, &asset), 6001);
}

#[test]
fn r6_burn_unstaked_asset_fails_not_staked() {
    let mut w = world();
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    assert_custom(w.act(Action::Burn, &user, &asset), 6004);
}

#[test]
fn r6_after_burn_claim_unstake_and_burn_all_fail_invalid_asset() {
    let mut w = world();
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + DAY);
    w.act(Action::Burn, &user, &asset).unwrap();
    w.set_time(T0 + 10 * DAY);
    assert_custom(w.act(Action::Claim, &user, &asset), 6000);
    assert_custom(w.act(Action::Unstake, &user, &asset), 6000);
    assert_custom(w.act(Action::Burn, &user, &asset), 6000);
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 10 * ONE + BURN_BONUS, "nothing more paid");
}

// ---------- R7 total_staked counter ----------

#[test]
fn r7_counter_is_zero_after_initialize() {
    let w = world();
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
}

#[test]
fn r7_counter_equals_number_of_staked_assets() {
    let mut w = world();
    let user = w.user.insecure_clone();
    let a: Vec<Pubkey> = (0..3).map(|_| w.mint_for_user()).collect();
    for (i, x) in a.iter().enumerate() {
        w.stake(&user, x).unwrap();
        assert_eq!(w.total_staked(&w.c), Some((i + 1).to_string()));
    }
    w.set_time(T0 + 2 * DAY);
    w.act(Action::Claim, &user, &a[0]).unwrap();
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("3"), "claim does not change it");
    w.act(Action::Unstake, &user, &a[1]).unwrap();
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("2"));
    w.act(Action::Burn, &user, &a[2]).unwrap();
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("1"));
}

#[test]
fn r7_counter_helper_never_goes_below_zero() {
    use core_staking::helpers::apply_delta;
    assert_eq!(apply_delta("0", 1).unwrap(), "1");
    assert_eq!(apply_delta("41", -1).unwrap(), "40");
    let err = apply_delta("0", -1).expect_err("underflow must fail");
    assert!(format!("{err:?}").contains("Underflow"), "{err:?}");
    assert!(apply_delta("abc", 1).is_err(), "malformed value");
}

#[test]
fn r7_only_the_pda_can_change_the_counter() {
    let mut w = world();
    let (admin, user) = (w.admin.insecure_clone(), w.user.insecure_clone());
    let e1 = w.core_set_counter(&admin, "999").expect_err("admin must not set it");
    let e2 = w.core_set_counter(&user, "999").expect_err("user must not set it");
    println!("admin direct update error: {}", e1.lines().next().unwrap_or(""));
    println!("user direct update error: {}", e2.lines().next().unwrap_or(""));
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
}

#[test]
fn r7_staking_in_one_collection_leaves_another_counter_untouched() {
    let mut w = world();
    let c2 = second_collection(&mut w);
    staked_asset(&mut w);
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("1"));
    assert_eq!(w.total_staked(&c2).as_deref(), Some("0"));
}

// ---------- R8 account substitution ----------

fn swap_key(ix: &mut anchor_lang::solana_program::instruction::Instruction, from: Pubkey, to: Pubkey) {
    for m in ix.accounts.iter_mut().filter(|m| m.pubkey == from) {
        m.pubkey = to;
    }
}

#[test]
fn r8_fake_core_program_fails_constraint_address() {
    let mut w = world();
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    let mut ix = w.stake_ix(&user.pubkey(), &asset, &w.c.clone());
    swap_key(&mut ix, mpl_core::ID, Pubkey::new_unique());
    assert_custom(w.run(ix, &user), 2012);
}

#[test]
fn r8_config_of_another_collection_fails_constraint_seeds() {
    let mut w = world();
    let c2 = second_collection(&mut w);
    let asset = w.mint_for_user();
    let user = w.user.insecure_clone();
    let mut ix = w.stake_ix(&user.pubkey(), &asset, &w.c.clone());
    swap_key(&mut ix, w.c.config, c2.config);
    assert_custom(w.run(ix, &user), 2006);
}

#[test]
fn r8_reward_mint_of_another_collection_fails_constraint_seeds() {
    let mut w = world();
    let c2 = second_collection(&mut w);
    let asset = staked_asset(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 2 * DAY);
    let mut ix = w.action_ix(Action::Claim, &user.pubkey(), &asset, &w.c.clone());
    swap_key(&mut ix, w.c.mint, c2.mint);
    swap_key(&mut ix, ata(&user.pubkey(), &w.c.mint), ata(&user.pubkey(), &c2.mint));
    assert_custom(w.run(ix, &user), 2006);
}
