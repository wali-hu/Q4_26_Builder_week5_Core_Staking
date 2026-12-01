use anchor_lang::prelude::*;

use mpl_core::{
    instructions::AddPluginV1CpiBuilder,
    types::{BurnDelegate, FreezeDelegate, Plugin, PluginAuthority},
};

use crate::{constants::*, errors::StakingError, helpers::*, state::Config};

#[derive(Accounts)]
pub struct Stake<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    /// CHECK: validated in the handler (Core owner, AssetV1, owner == user, in this collection)
    #[account(mut)]
    pub asset: UncheckedAccount<'info>,
    /// CHECK: validated in the handler (Core CollectionV1 whose update authority is our PDA)
    #[account(mut)]
    pub collection: UncheckedAccount<'info>,
    /// CHECK: PDA, the collection's update authority.
    #[account(seeds = [UPDATE_AUTHORITY_SEED, collection.key().as_ref()], bump = config.update_authority_bump)]
    pub update_authority: UncheckedAccount<'info>,
    #[account(seeds = [CONFIG_SEED, collection.key().as_ref()], bump = config.config_bump)]
    pub config: Account<'info, Config>,
    /// CHECK: address constraint
    #[account(address = mpl_core::ID)]
    pub mpl_core_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> Stake<'info> {
    pub fn stake(&mut self) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let collection_key = self.collection.key();
        let base = load_asset(&self.asset, &self.user.key(), &collection_key)?;
        check_collection(&self.collection, &self.update_authority.key())?;

        let info = read_stake_info(&self.asset, &base)?;
        require!(!info.staked, StakingError::AlreadyStaked);

        let ua_seeds: &[&[u8]] = &[UPDATE_AUTHORITY_SEED, collection_key.as_ref(), &[self.config.update_authority_bump]];
        let (core, asset, collection, user, ua, system) = (
            self.mpl_core_program.to_account_info(),
            self.asset.to_account_info(),
            self.collection.to_account_info(),
            self.user.to_account_info(),
            self.update_authority.to_account_info(),
            self.system_program.to_account_info(),
        );
        let cx = CoreCtx {
            core: &core,
            asset: &asset,
            collection: &collection,
            payer: &user,
            update_authority: &ua,
            system_program: &system,
        };

        // 1. Staking state in the asset's Attributes (authority-managed, PDA signs).
        let mut list = info.list;
        set(&mut list, KEY_STAKED, "true".to_string());
        set(&mut list, KEY_STAKED_AT, now.to_string());
        set(&mut list, KEY_LAST_CLAIMED, now.to_string());
        cx.write_attributes(info.exists, list, ua_seeds)?;

        // 2. BurnDelegate and FreezeDelegate are owner-managed: the OWNER signs the add
        //    (plain invoke, the user signed the transaction) and hands authority to the
        //    collection's update authority (our PDA). Freeze is added last.
        AddPluginV1CpiBuilder::new(&core)
            .asset(&asset)
            .collection(Some(&collection))
            .payer(&user)
            .authority(Some(&user))
            .system_program(&system)
            .plugin(Plugin::BurnDelegate(BurnDelegate {}))
            .init_authority(PluginAuthority::UpdateAuthority)
            .invoke()?;
        AddPluginV1CpiBuilder::new(&core)
            .asset(&asset)
            .collection(Some(&collection))
            .payer(&user)
            .authority(Some(&user))
            .system_program(&system)
            .plugin(Plugin::FreezeDelegate(FreezeDelegate { frozen: true }))
            .init_authority(PluginAuthority::UpdateAuthority)
            .invoke()?;

        // 3. Collection counter +1.
        cx.bump_total_staked(1, ua_seeds)?;
        Ok(())
    }
}
