//! VERIFY phase: adversarial tests on top of the spec tests (tests/staking.rs is not touched).
//! Mostly "go around the program": the owner calls Core directly to escape the freeze,
//! forge the reward clock or burn early; plus substitution, overflow and an invariant run.
mod common;

use {
    anchor_lang::{
        prelude::Pubkey,
        solana_program::{instruction::Instruction, system_program},
        InstructionData, ToAccountMetas,
    },
    common::*,
    mpl_core::{
        instructions::{
            AddPluginV1Builder, BurnV1Builder, RemovePluginV1Builder, RevokePluginAuthorityV1Builder,
            UpdatePluginV1Builder,
        },
        types::{Attribute, Attributes, BurnDelegate, FreezeDelegate, Plugin, PluginType},
    },
    solana_keypair::Keypair,
    solana_signer::Signer,
};

fn staked(w: &mut World) -> Pubkey {
    let a = w.mint_for_user();
    let user = w.user.insecure_clone();
    w.stake(&user, &a).expect("stake");
    a
}

fn swap_key(ix: &mut Instruction, from: Pubkey, to: Pubkey) {
    for m in ix.accounts.iter_mut().filter(|m| m.pubkey == from) {
        m.pubkey = to;
    }
}

fn assert_frozen_and_counted(w: &World, a: &Pubkey) {
    assert!(w.asset(a).plugin_list.freeze_delegate.as_ref().unwrap().freeze_delegate.frozen);
    assert_eq!(w.stake_attr(a, "staked").as_deref(), Some("true"));
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("1"));
}

// ---------- the owner goes straight to Core while staked ----------

#[test]
fn v_owner_cannot_thaw_directly_through_core() {
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    let ix = UpdatePluginV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(user.pubkey())
        .plugin(Plugin::FreezeDelegate(FreezeDelegate { frozen: false }))
        .instruction();
    let e = w.run(ix, &user).expect_err("owner must not thaw");
    println!("owner thaw: {}", e.lines().next().unwrap());
    assert_frozen_and_counted(&w, &a);
}

#[test]
fn v_owner_cannot_remove_or_revoke_the_freeze_while_staked() {
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    let rm = RemovePluginV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(user.pubkey())
        .plugin_type(PluginType::FreezeDelegate)
        .instruction();
    let e1 = w.run(rm, &user).expect_err("remove frozen FreezeDelegate");
    let revoke = RevokePluginAuthorityV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(user.pubkey())
        .plugin_type(PluginType::FreezeDelegate)
        .instruction();
    let e2 = w.run(revoke, &user).expect_err("revoke frozen FreezeDelegate");
    println!("owner remove: {}\nowner revoke: {}", e1.lines().next().unwrap(), e2.lines().next().unwrap());
    assert_frozen_and_counted(&w, &a);
}

#[test]
fn v_owner_revoking_burn_delegate_only_blocks_burn_not_unstake() {
    // Revoking BurnDelegate would block burn_staked_nft but must not unfreeze anything.
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    let revoke = RevokePluginAuthorityV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(user.pubkey())
        .plugin_type(PluginType::BurnDelegate)
        .instruction();
    let res = w.run(revoke, &user);
    println!("owner revoke BurnDelegate: {:?}", res.as_ref().map_err(|e| e.lines().next().unwrap().to_string()));
    assert_frozen_and_counted(&w, &a);

    // Core allows it (BurnDelegate has no revoke rule). Effect: burn-to-earn is now refused
    // as a whole (no bonus minted, still staked), and unstake keeps working, so the NFT is not stuck.
    w.set_time(T0 + 3 * DAY);
    assert_custom(w.act(Action::Burn, &user, &a), 6010); // BurnDelegateNotHeld
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 0, "nothing minted");
    assert_frozen_and_counted(&w, &a);
    w.act(Action::Unstake, &user, &a).expect("unstake still works");
    assert_eq!(w.rewards(&user.pubkey(), &w.c), 30 * ONE);
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
}

#[test]
fn v_owner_cannot_burn_a_staked_asset_directly() {
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    let ix = BurnV1Builder::new().asset(a).collection(Some(w.c.collection)).payer(user.pubkey()).instruction();
    let e = w.run(ix, &user).expect_err("direct burn of frozen asset");
    println!("owner direct burn: {}", e.lines().next().unwrap());
    assert_frozen_and_counted(&w, &a);
}

#[test]
fn v_owner_cannot_forge_staked_at_to_earn_more() {
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    let forged = Plugin::Attributes(Attributes {
        attribute_list: vec![
            Attribute { key: "staked".into(), value: "true".into() },
            Attribute { key: "staked_at".into(), value: "0".into() },
            Attribute { key: "last_claimed".into(), value: "0".into() },
        ],
    });
    let ix = UpdatePluginV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(user.pubkey())
        .plugin(forged)
        .instruction();
    let e = w.run(ix, &user).expect_err("owner must not edit Attributes");
    println!("owner forge attributes: {}", e.lines().next().unwrap());
    assert_eq!(w.stake_attr(&a, "last_claimed"), Some(T0.to_string()));
}

#[test]
fn v_admin_cannot_edit_a_users_staking_attributes_either() {
    let mut w = world();
    let a = staked(&mut w);
    let admin = w.admin.insecure_clone();
    let ix = UpdatePluginV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(admin.pubkey())
        .plugin(Plugin::Attributes(Attributes { attribute_list: vec![] }))
        .instruction();
    assert!(w.run(ix, &admin).is_err());
    assert_eq!(w.stake_attr(&a, "staked").as_deref(), Some("true"));
}

// ---------- the owner prepares the asset before staking ----------

#[test]
fn v_pre_added_own_freeze_delegate_makes_stake_fail_cleanly() {
    // A FreezeDelegate the user controls would let them thaw at will. Stake must not accept it.
    let mut w = world();
    let a = w.mint_for_user();
    let user = w.user.insecure_clone();
    let add = AddPluginV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(user.pubkey())
        .plugin(Plugin::FreezeDelegate(FreezeDelegate { frozen: false }))
        .instruction();
    w.run(add, &user).expect("owner adds own FreezeDelegate");
    let e = w.stake(&user, &a).expect_err("stake must fail");
    println!("stake with pre-added FreezeDelegate: {}", e.lines().next().unwrap());
    assert!(w.asset(&a).plugin_list.attributes.is_none(), "whole stake rolled back");
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
}

#[test]
fn v_pre_added_own_burn_delegate_makes_stake_fail_cleanly() {
    let mut w = world();
    let a = w.mint_for_user();
    let user = w.user.insecure_clone();
    let add = AddPluginV1Builder::new()
        .asset(a)
        .collection(Some(w.c.collection))
        .payer(user.pubkey())
        .plugin(Plugin::BurnDelegate(BurnDelegate {}))
        .instruction();
    w.run(add, &user).expect("owner adds own BurnDelegate");
    assert!(w.stake(&user, &a).is_err());
    assert_eq!(w.total_staked(&w.c).as_deref(), Some("0"));
}

// ---------- account substitution beyond R8 ----------

#[test]
fn v_non_core_account_as_asset_fails_invalid_asset() {
    let mut w = world();
    let user = w.user.insecure_clone();
    // The config PDA: real data, wrong owner (our program).
    let ix = w.stake_ix(&user.pubkey(), &w.c.config, &w.c.clone());
    assert_custom(w.run(ix, &user), 6000);
    // A plain wallet.
    let ix = w.stake_ix(&user.pubkey(), &user.pubkey(), &w.c.clone());
    assert_custom(w.run(ix, &user), 6000);
}

#[test]
fn v_collection_passed_as_asset_fails_invalid_asset() {
    let mut w = world();
    let user = w.user.insecure_clone();
    let ix = w.stake_ix(&user.pubkey(), &w.c.collection, &w.c.clone());
    assert_custom(w.run(ix, &user), 6000);
}

#[test]
fn v_fake_update_authority_fails_constraint_seeds() {
    let mut w = world();
    let a = w.mint_for_user();
    let user = w.user.insecure_clone();
    let mut ix = w.stake_ix(&user.pubkey(), &a, &w.c.clone());
    swap_key(&mut ix, w.c.ua, user.pubkey());
    assert_custom(w.run(ix, &user), 2006);
}

#[test]
fn v_unknown_collection_without_config_fails_account_not_initialized() {
    let mut w = world();
    let a = w.mint_for_user();
    let user = w.user.insecure_clone();
    let fake = coll_for(Pubkey::new_unique());
    let ix = w.stake_ix(&user.pubkey(), &a, &fake);
    assert_custom(w.run(ix, &user), 3012);
}

#[test]
fn v_rewards_go_only_to_the_signers_ata() {
    // Swap the reward ATA for the attacker's own ATA while the victim's asset is used:
    // the owner check fails first, so nothing is minted anywhere.
    let mut w = world();
    let a = staked(&mut w);
    let other = w.other.insecure_clone();
    w.set_time(T0 + 5 * DAY);
    assert_custom(w.act(Action::Claim, &other, &a), 6001);
    assert_eq!(w.rewards(&other.pubkey(), &w.c), 0);
    assert_eq!(w.rewards(&w.user.pubkey(), &w.c), 0);
}

#[test]
fn v_user_must_sign() {
    // Same stake instruction, but `user` is not marked as a signer and someone else pays.
    let mut w = world();
    let a = w.mint_for_user();
    let other = w.other.insecure_clone();
    let mut ix = w.stake_ix(&w.user.pubkey(), &a, &w.c.clone());
    for m in ix.accounts.iter_mut().filter(|m| m.pubkey == w.user.pubkey()) {
        m.is_signer = false;
    }
    assert_custom(send(&mut w.svm, &[ix], &[&other]), 3010);
}

// ---------- time and arithmetic edges ----------

#[test]
fn v_clock_before_last_claimed_fails_invalid_attribute() {
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 - 10);
    assert_custom(w.act(Action::Claim, &user, &a), 6007);
}

#[test]
fn v_unstake_exactly_at_the_freeze_boundary_succeeds() {
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + FREEZE_DAYS as i64 * DAY);
    w.act(Action::Unstake, &user, &a).expect("boundary is inclusive");
}

fn custom_collection(w: &mut World, points_per_day: u64, freeze_days: u16, burn_bonus: u64) -> Coll {
    let kp = Keypair::new();
    let admin = w.admin.insecure_clone();
    let c = coll_for(kp.pubkey());
    let ix = Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::Initialize {
            name: "N".repeat(32),
            uri: format!("https://example.com/{}", "u".repeat(180)),
            points_per_day,
            freeze_period_days: freeze_days,
            burn_bonus,
        }
        .data(),
        core_staking::accounts::Initialize {
            admin: admin.pubkey(),
            collection: kp.pubkey(),
            update_authority: c.ua,
            config: c.config,
            rewards_mint: c.mint,
            mpl_core_program: mpl_core::ID,
            token_program: anchor_spl::token::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send(&mut w.svm, &[ix], &[&admin, &kp]).expect("initialize with custom params");
    c
}

#[test]
fn v_reward_overflow_fails_overflow_instead_of_wrapping() {
    let mut w = world();
    w.c = custom_collection(&mut w, u64::MAX, 0, 0);
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 2 * DAY);
    assert_custom(w.act(Action::Claim, &user, &a), 6008);
}

#[test]
fn v_burn_bonus_overflow_fails_overflow() {
    let mut w = world();
    w.c = custom_collection(&mut w, u64::MAX, 0, u64::MAX);
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + DAY);
    assert_custom(w.act(Action::Burn, &user, &a), 6008);
}

#[test]
fn v_max_freeze_period_does_not_overflow() {
    let mut w = world();
    w.c = custom_collection(&mut w, 1, u16::MAX, 0);
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + 365 * DAY);
    assert_custom(w.act(Action::Unstake, &user, &a), 6005);
}

#[test]
fn v_long_name_and_uri_fit_and_counter_grows_past_one_digit() {
    // 32-char name + ~200-char uri at initialize (custom_collection), then 11 stakes so
    // "total_staked" grows from 1 to 2 characters (Core reallocates, the user pays).
    let mut w = world();
    w.c = custom_collection(&mut w, ONE, 0, 0);
    let user = w.user.insecure_clone();
    let mut max_cu = 0;
    for i in 1..=11u32 {
        let a = w.mint_for_user();
        max_cu = max_cu.max(w.stake(&user, &a).unwrap());
        assert_eq!(w.total_staked(&w.c), Some(i.to_string()));
    }
    println!("max stake CU over 11 stakes: {max_cu}");
}

// ---------- cheap invariant run ----------

/// Deterministic pseudo-random sequence of stake / claim / unstake / burn / time jumps over
/// 4 assets. After every step: counter == assets the model thinks are staked, and each
/// user's reward balance == the model's expected total.
#[test]
fn v_invariant_counter_and_rewards_match_a_model() {
    for seed in [1u64, 7, 42] {
        let mut w = world();
        let user = w.user.insecure_clone();
        let assets: Vec<Pubkey> = (0..4).map(|_| w.mint_for_user()).collect();
        // model per asset: None = idle, Some((staked_at, last_claimed)); burned flag
        let mut model: Vec<Option<(i64, i64)>> = vec![None; 4];
        let mut burned = [false; 4];
        let mut expected_rewards: u64 = 0;
        let mut now = T0;
        let mut rng = seed;
        let mut next = || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            rng >> 33
        };
        for _ in 0..40 {
            let op = next() % 5;
            let i = (next() % 4) as usize;
            let a = assets[i];
            match op {
                0 => {
                    let ok = w.stake(&user, &a).is_ok();
                    assert_eq!(ok, !burned[i] && model[i].is_none(), "stake outcome, seed {seed}");
                    if ok {
                        model[i] = Some((now, now));
                    }
                }
                1 => {
                    let res = w.act(Action::Claim, &user, &a);
                    match model[i] {
                        Some((s, last)) if !burned[i] && (now - last) / DAY >= 1 => {
                            res.expect("claim should succeed");
                            let days = (now - last) / DAY;
                            expected_rewards += days as u64 * POINTS_PER_DAY;
                            model[i] = Some((s, last + days * DAY));
                        }
                        _ => assert!(res.is_err(), "claim should fail, seed {seed}"),
                    }
                }
                2 => {
                    let res = w.act(Action::Unstake, &user, &a);
                    match model[i] {
                        Some((s, last)) if !burned[i] && now - s >= FREEZE_DAYS as i64 * DAY => {
                            res.expect("unstake should succeed");
                            expected_rewards += ((now - last) / DAY) as u64 * POINTS_PER_DAY;
                            model[i] = None;
                        }
                        _ => assert!(res.is_err(), "unstake should fail, seed {seed}"),
                    }
                }
                3 => {
                    let res = w.act(Action::Burn, &user, &a);
                    match model[i] {
                        Some((_, last)) if !burned[i] => {
                            res.expect("burn should succeed");
                            expected_rewards += ((now - last) / DAY) as u64 * POINTS_PER_DAY + BURN_BONUS;
                            model[i] = None;
                            burned[i] = true;
                        }
                        _ => assert!(res.is_err(), "burn should fail, seed {seed}"),
                    }
                }
                _ => {
                    now += (next() % (3 * DAY as u64)) as i64;
                    w.set_time(now);
                }
            }
            let staked_count = model.iter().filter(|m| m.is_some()).count();
            assert_eq!(w.total_staked(&w.c), Some(staked_count.to_string()), "counter, seed {seed}");
            assert_eq!(w.rewards(&user.pubkey(), &w.c), expected_rewards, "rewards, seed {seed}");
        }
    }
}

// ---------- review follow-ups: exact error codes, rent refund, R8 on every instruction ----------

#[test]
fn v_second_initialize_fails_because_the_account_is_already_in_use() {
    let mut w = world();
    let admin = w.admin.insecure_clone();
    let kp = Keypair::new();
    send(&mut w.svm, &[initialize_ix(&admin.pubkey(), &kp.pubkey())], &[&admin, &kp]).unwrap();
    let e = send(&mut w.svm, &[initialize_ix(&admin.pubkey(), &kp.pubkey())], &[&admin, &kp]).unwrap_err();
    assert!(e.contains("already in use"), "{e}");
}

#[test]
fn v_direct_transfer_of_staked_asset_fails_with_core_frozen_rejection() {
    let mut w = world();
    let a = staked(&mut w);
    let (user, other) = (w.user.insecure_clone(), w.other.pubkey());
    let e = w.core_transfer(&user, &a, &other).unwrap_err();
    println!("direct transfer while staked: {}", e.lines().next().unwrap());
    assert!(e.contains("Custom(9)"), "Core InvalidAuthority expected:\n{e}");
}

#[test]
fn v_direct_counter_update_fails_with_core_invalid_authority() {
    let mut w = world();
    let (admin, user) = (w.admin.insecure_clone(), w.user.insecure_clone());
    assert_custom(w.core_set_counter(&admin, "999"), 9);
    assert_custom(w.core_set_counter(&user, "999"), 9);
}

#[test]
fn v_burn_refunds_the_asset_rent_to_the_owner() {
    let mut w = world();
    let a = staked(&mut w);
    let user = w.user.insecure_clone();
    w.set_time(T0 + DAY);
    w.act(Action::Claim, &user, &a).unwrap(); // creates the reward ATA first
    w.set_time(T0 + 2 * DAY);
    let user_before = w.svm.get_balance(&user.pubkey()).unwrap();
    let asset_before = w.svm.get_balance(&a).unwrap();
    w.act(Action::Burn, &user, &a).unwrap();
    let user_after = w.svm.get_balance(&user.pubkey()).unwrap();
    let asset_after = w.svm.get_balance(&a).unwrap();
    let refund = asset_before - asset_after;
    println!("asset lamports {asset_before} -> {asset_after}, refund {refund}");
    assert!(refund > 0);
    assert_eq!(user_after, user_before + refund - 5_000, "owner gets the refund, pays only the fee");
}

fn all_instruction_ixs(w: &mut World) -> Vec<(&'static str, Instruction, Vec<Keypair>)> {
    let a = staked(w);
    let (user, admin) = (w.user.insecure_clone(), w.admin.insecure_clone());
    let c = w.c;
    let new_asset = Keypair::new();
    let mint = w.mint_ix(&admin.pubkey(), &user.pubkey(), &new_asset.pubkey(), &c);
    vec![
        ("mint_nft", mint, vec![admin, new_asset]),
        ("claim", w.action_ix(Action::Claim, &user.pubkey(), &a, &c), vec![user.insecure_clone()]),
        ("unstake", w.action_ix(Action::Unstake, &user.pubkey(), &a, &c), vec![user.insecure_clone()]),
        ("burn", w.action_ix(Action::Burn, &user.pubkey(), &a, &c), vec![user]),
    ]
}

fn run_with(w: &mut World, name: &str, ix: Instruction, signers: &[Keypair]) -> Result<u64, String> {
    let refs: Vec<&Keypair> = signers.iter().collect();
    send(&mut w.svm, &[ix], &refs).map_err(|e| format!("[{name}] {e}"))
}

#[test]
fn v_fake_core_program_is_rejected_by_every_instruction() {
    let mut w = world();
    w.set_time(T0);
    for (name, mut ix, signers) in all_instruction_ixs(&mut w) {
        swap_key(&mut ix, mpl_core::ID, Pubkey::new_unique());
        assert_custom(run_with(&mut w, name, ix, &signers), 2012);
    }
}

#[test]
fn v_config_of_another_collection_is_rejected_by_every_instruction() {
    let mut w = world();
    let admin = w.admin.insecure_clone();
    let c2 = init_collection(&mut w.svm, &admin).unwrap();
    let c1 = w.c;
    for (name, mut ix, signers) in all_instruction_ixs(&mut w) {
        swap_key(&mut ix, c1.config, c2.config);
        assert_custom(run_with(&mut w, name, ix, &signers), 2006);
    }
}
