//! Shared LiteSVM setup: our program + the Metaplex Core binary dumped from devnet.
#![allow(dead_code)]

use {
    anchor_lang::{
        prelude::Pubkey,
        solana_program::{instruction::Instruction, system_program},
        AccountDeserialize, InstructionData, ToAccountMetas,
    },
    core_staking::state::Config,
    litesvm::LiteSVM,
    mpl_core::{
        instructions::{TransferV1Builder, UpdateCollectionPluginV1Builder},
        types::{Attribute, Attributes, Plugin},
        Asset, Collection,
    },
    solana_keypair::Keypair,
    solana_message::{Message, VersionedMessage},
    solana_signer::Signer,
    solana_transaction::versioned::VersionedTransaction,
};

pub const T0: i64 = 1_780_000_000;
pub const DAY: i64 = 86_400;
pub const ONE: u64 = 1_000_000; // reward mint has 6 decimals
pub const POINTS_PER_DAY: u64 = 10 * ONE;
pub const FREEZE_DAYS: u16 = 2;
pub const BURN_BONUS: u64 = 1_000 * ONE;

const PROGRAM: &[u8] = include_bytes!(concat!(env!("CARGO_TARGET_TMPDIR"), "/../deploy/core_staking.so"));
const CORE_SO: &[u8] = include_bytes!("../../../../programs-bin/mpl_core_devnet.so");

/// Addresses of one staking collection.
#[derive(Clone, Copy)]
pub struct Coll {
    pub collection: Pubkey,
    pub ua: Pubkey,
    pub config: Pubkey,
    pub mint: Pubkey,
}

pub struct World {
    pub svm: LiteSVM,
    pub admin: Keypair,
    pub user: Keypair,
    pub other: Keypair,
    pub c: Coll,
}

pub enum Action {
    Claim,
    Unstake,
    Burn,
}

pub fn send(svm: &mut LiteSVM, ixs: &[Instruction], signers: &[&Keypair]) -> Result<u64, String> {
    let msg = Message::new_with_blockhash(ixs, Some(&signers[0].pubkey()), &svm.latest_blockhash());
    let tx = VersionedTransaction::try_new(VersionedMessage::Legacy(msg), signers).unwrap();
    let res = svm
        .send_transaction(tx)
        .map(|m| m.compute_units_consumed)
        .map_err(|e| format!("{:?}\n{}", e.err, e.meta.logs.join("\n")));
    svm.expire_blockhash();
    res
}

pub fn assert_custom<T: std::fmt::Debug>(res: Result<T, String>, code: u32) {
    let err = res.expect_err("transaction should have failed");
    assert!(err.contains(&format!("Custom({code})")), "expected Custom({code}), got:\n{err}");
}

pub fn coll_for(collection: Pubkey) -> Coll {
    let pid = core_staking::ID;
    let ua = Pubkey::find_program_address(&[b"update_authority", collection.as_ref()], &pid).0;
    let config = Pubkey::find_program_address(&[b"config", collection.as_ref()], &pid).0;
    let mint = Pubkey::find_program_address(&[b"rewards", config.as_ref()], &pid).0;
    Coll { collection, ua, config, mint }
}

pub fn initialize_ix(admin: &Pubkey, collection: &Pubkey) -> Instruction {
    let c = coll_for(*collection);
    Instruction::new_with_bytes(
        core_staking::ID,
        &core_staking::instruction::Initialize {
            name: "Staking Club".into(),
            uri: "https://example.com/collection.json".into(),
            points_per_day: POINTS_PER_DAY,
            freeze_period_days: FREEZE_DAYS,
            burn_bonus: BURN_BONUS,
        }
        .data(),
        core_staking::accounts::Initialize {
            admin: *admin,
            collection: *collection,
            update_authority: c.ua,
            config: c.config,
            rewards_mint: c.mint,
            mpl_core_program: mpl_core::ID,
            token_program: anchor_spl::token::ID,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// Runs initialize with a fresh collection keypair; returns its addresses.
pub fn init_collection(svm: &mut LiteSVM, admin: &Keypair) -> Result<Coll, String> {
    let kp = Keypair::new();
    send(svm, &[initialize_ix(&admin.pubkey(), &kp.pubkey())], &[admin, &kp])?;
    Ok(coll_for(kp.pubkey()))
}

pub fn world() -> World {
    let mut svm = LiteSVM::new();
    svm.add_program(core_staking::ID, PROGRAM).unwrap();
    svm.add_program(mpl_core::ID, CORE_SO).unwrap();
    let (admin, user, other) = (Keypair::new(), Keypair::new(), Keypair::new());
    for k in [&admin, &user, &other] {
        svm.airdrop(&k.pubkey(), 100_000_000_000).unwrap();
    }
    let mut w = World { svm, admin, user, other, c: coll_for(Pubkey::default()) };
    w.set_time(T0);
    let admin = w.admin.insecure_clone();
    w.c = init_collection(&mut w.svm, &admin).expect("initialize");
    w
}

impl World {
    pub fn set_time(&mut self, t: i64) {
        let mut clock: anchor_lang::prelude::Clock = self.svm.get_sysvar();
        clock.unix_timestamp = t;
        self.svm.set_sysvar(&clock);
    }

    pub fn mint_ix(&self, signer: &Pubkey, owner: &Pubkey, asset: &Pubkey, c: &Coll) -> Instruction {
        Instruction::new_with_bytes(
            core_staking::ID,
            &core_staking::instruction::MintNft { name: "Staker #1".into(), uri: "https://example.com/1.json".into() }.data(),
            core_staking::accounts::MintNft {
                admin: *signer,
                owner: *owner,
                asset: *asset,
                collection: c.collection,
                update_authority: c.ua,
                config: c.config,
                mpl_core_program: mpl_core::ID,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        )
    }

    /// `signer` mints an asset in collection `c` for `owner`.
    pub fn try_mint(&mut self, signer: &Keypair, owner: &Pubkey, c: &Coll) -> Result<Pubkey, String> {
        let asset = Keypair::new();
        let ix = self.mint_ix(&signer.pubkey(), owner, &asset.pubkey(), c);
        send(&mut self.svm, &[ix], &[signer, &asset])?;
        Ok(asset.pubkey())
    }

    /// Admin mints an asset in the main collection for `user`.
    pub fn mint_for_user(&mut self) -> Pubkey {
        let (admin, user, c) = (self.admin.insecure_clone(), self.user.pubkey(), self.c);
        self.try_mint(&admin, &user, &c).expect("mint")
    }

    pub fn stake_ix(&self, user: &Pubkey, asset: &Pubkey, c: &Coll) -> Instruction {
        Instruction::new_with_bytes(
            core_staking::ID,
            &core_staking::instruction::Stake {}.data(),
            core_staking::accounts::Stake {
                user: *user,
                asset: *asset,
                collection: c.collection,
                update_authority: c.ua,
                config: c.config,
                mpl_core_program: mpl_core::ID,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        )
    }

    pub fn action_ix(&self, action: Action, user: &Pubkey, asset: &Pubkey, c: &Coll) -> Instruction {
        let data = match action {
            Action::Claim => core_staking::instruction::ClaimRewards {}.data(),
            Action::Unstake => core_staking::instruction::Unstake {}.data(),
            Action::Burn => core_staking::instruction::BurnStakedNft {}.data(),
        };
        Instruction::new_with_bytes(
            core_staking::ID,
            &data,
            core_staking::accounts::StakeAction {
                user: *user,
                asset: *asset,
                collection: c.collection,
                update_authority: c.ua,
                config: c.config,
                rewards_mint: c.mint,
                user_rewards_ata: ata(user, &c.mint),
                mpl_core_program: mpl_core::ID,
                token_program: anchor_spl::token::ID,
                associated_token_program: anchor_spl::associated_token::ID,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        )
    }

    pub fn run(&mut self, ix: Instruction, signer: &Keypair) -> Result<u64, String> {
        send(&mut self.svm, &[ix], &[signer])
    }

    pub fn stake(&mut self, signer: &Keypair, asset: &Pubkey) -> Result<u64, String> {
        let ix = self.stake_ix(&signer.pubkey(), asset, &self.c.clone());
        self.run(ix, signer)
    }

    pub fn act(&mut self, action: Action, signer: &Keypair, asset: &Pubkey) -> Result<u64, String> {
        let ix = self.action_ix(action, &signer.pubkey(), asset, &self.c.clone());
        self.run(ix, signer)
    }

    /// A plain Core TransferV1 signed by `signer` (not through our program).
    pub fn core_transfer(&mut self, signer: &Keypair, asset: &Pubkey, new_owner: &Pubkey) -> Result<u64, String> {
        let ix = TransferV1Builder::new()
            .asset(*asset)
            .collection(Some(self.c.collection))
            .payer(signer.pubkey())
            .new_owner(*new_owner)
            .instruction();
        self.run(ix, signer)
    }

    /// A plain Core UpdateCollectionPluginV1 signed by `signer` that tries to set the counter.
    pub fn core_set_counter(&mut self, signer: &Keypair, value: &str) -> Result<u64, String> {
        let ix = UpdateCollectionPluginV1Builder::new()
            .collection(self.c.collection)
            .payer(signer.pubkey())
            .plugin(Plugin::Attributes(Attributes {
                attribute_list: vec![Attribute { key: "total_staked".into(), value: value.into() }],
            }))
            .instruction();
        self.run(ix, signer)
    }

    pub fn asset(&self, asset: &Pubkey) -> Box<Asset> {
        Asset::deserialize(&self.svm.get_account(asset).unwrap().data).unwrap()
    }

    pub fn asset_len(&self, asset: &Pubkey) -> usize {
        self.svm.get_account(asset).unwrap().data.len()
    }

    pub fn collection(&self, c: &Coll) -> Box<Collection> {
        Collection::deserialize(&self.svm.get_account(&c.collection).unwrap().data).unwrap()
    }

    pub fn attr(list: &[Attribute], key: &str) -> Option<String> {
        list.iter().find(|a| a.key == key).map(|a| a.value.clone())
    }

    pub fn stake_attr(&self, asset: &Pubkey, key: &str) -> Option<String> {
        let a = self.asset(asset);
        a.plugin_list.attributes.as_ref().and_then(|p| Self::attr(&p.attributes.attribute_list, key))
    }

    pub fn total_staked(&self, c: &Coll) -> Option<String> {
        let col = self.collection(c);
        col.plugin_list.attributes.as_ref().and_then(|p| Self::attr(&p.attributes.attribute_list, "total_staked"))
    }

    pub fn config(&self, c: &Coll) -> Config {
        Config::try_deserialize(&mut &self.svm.get_account(&c.config).unwrap().data[..]).unwrap()
    }

    /// Reward token balance of `owner` in collection `c` (0 if the ATA does not exist).
    pub fn rewards(&self, owner: &Pubkey, c: &Coll) -> u64 {
        match self.svm.get_account(&ata(owner, &c.mint)) {
            Some(acc) if acc.data.len() >= 72 => u64::from_le_bytes(acc.data[64..72].try_into().unwrap()),
            _ => 0,
        }
    }
}

pub fn ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    anchor_spl::associated_token::get_associated_token_address(owner, mint)
}
