use anchor_lang::prelude::*;

use mpl_core::instructions::CreateV2CpiBuilder;

use crate::{constants::*, state::Config};

#[derive(Accounts)]
pub struct MintNft<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    /// CHECK: any wallet; it becomes the owner of the new asset.
    pub owner: UncheckedAccount<'info>,
    /// New Core asset account (fresh keypair).
    #[account(mut)]
    pub asset: Signer<'info>,
    /// CHECK: Core validates it; its key also derives the config and authority PDAs.
    #[account(mut)]
    pub collection: UncheckedAccount<'info>,
    /// CHECK: PDA, the collection's update authority.
    #[account(seeds = [UPDATE_AUTHORITY_SEED, collection.key().as_ref()], bump = config.update_authority_bump)]
    pub update_authority: UncheckedAccount<'info>,
    #[account(seeds = [CONFIG_SEED, collection.key().as_ref()], bump = config.config_bump, has_one = admin)]
    pub config: Account<'info, Config>,
    /// CHECK: address constraint
    #[account(address = mpl_core::ID)]
    pub mpl_core_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

impl<'info> MintNft<'info> {
    pub fn mint_nft(&mut self, name: String, uri: String) -> Result<()> {
        let collection_key = self.collection.key();
        let ua_seeds: &[&[u8]] = &[UPDATE_AUTHORITY_SEED, collection_key.as_ref(), &[self.config.update_authority_bump]];

        // The collection's update authority (our PDA) must sign to add an asset to it.
        CreateV2CpiBuilder::new(&self.mpl_core_program.to_account_info())
            .asset(&self.asset.to_account_info())
            .collection(Some(&self.collection.to_account_info()))
            .authority(Some(&self.update_authority.to_account_info()))
            .payer(&self.admin.to_account_info())
            .owner(Some(&self.owner.to_account_info()))
            .update_authority(None)
            .system_program(&self.system_program.to_account_info())
            .name(name)
            .uri(uri)
            .invoke_signed(&[ua_seeds])?;
        Ok(())
    }
}
