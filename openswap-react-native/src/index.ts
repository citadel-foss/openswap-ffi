import installer from './NativeOpenswapReactNative'
import openswapBindings, {
  Taker,
  LnRoutedSwapParams,
  LnSwapParams,
  listLightningSwapsFromFile as generatedListLightningSwapsFromFile,
  restoreWalletFromBackup as generatedRestoreWalletFromBackup,
  restoreWalletFromSeedPhrase as generatedRestoreWalletFromSeedPhrase,
  setupLogging as generatedSetupLogging,
  validateSeedPhrase as generatedValidateSeedPhrase,
  type Address,
  type BackendConfig,
  type Balances,
  type BondHint,
  type LdkServerConfig,
  type LightningOffer,
  type LnRoutedSwapReport,
  type LnSwapReport,
  type LnSwapStatus,
  type MakerOfferCandidate,
  type OfferBook,
  type RestoreOptions,
  type RpcConfig,
  type SwapParams,
  type SwapReport,
  type TakerLike,
} from './generated/openswap'

export { TakerError } from './generated/openswap'
export { LnRoutedSwapParams, LnSwapParams }
export type {
  Address,
  BackendConfig,
  Balances,
  BondHint,
  LdkServerConfig,
  LightningOffer,
  LnRoutedSwapReport,
  LnSwapReport,
  LnSwapStatus,
  MakerOfferCandidate,
  OfferBook,
  RestoreOptions,
  RpcConfig,
  SwapParams,
  SwapReport,
}

export const AddressType = {
  P2WPKH: 'P2WPKH',
  P2TR: 'P2TR',
} as const
export type AddressType = (typeof AddressType)[keyof typeof AddressType]

export type TakerInitConfig = {
  dataDir?: string | null
  walletFileName?: string | null
  rpcConfig?: RpcConfig | null
  controlPort?: number | null
  torAuthPassword?: string | null
  zmqAddr: string
  password?: string | null
  nostrRelays?: string[] | null
  backendConfig?: BackendConfig | null
  checkBlocklist?: boolean | null
  ldkServer?: LdkServerConfig | null
}

export type RestoreFromBackupConfig = {
  dataDir?: string | null
  walletFileName?: string | null
  backendConfig: BackendConfig
  backupFilePath: string
  /** Backup password. It also becomes the restored wallet's password. */
  password: string
  options?: RestoreOptions | null
}

export type RestoreFromSeedPhraseConfig = {
  dataDir?: string | null
  walletFileName: string
  backendConfig: BackendConfig
  phrase: string
  /** Password for the restored wallet. */
  password: string
  options?: RestoreOptions | null
}

export class OpenswapTaker {
  private constructor(private readonly taker: TakerLike) {}

  static async setupLogging(
    dataDir: string | null | undefined,
    level: string,
    toStdout: boolean = false,
  ): Promise<void> {
    generatedSetupLogging(dataDir ?? undefined, level, toStdout)
  }

  static async init(config: TakerInitConfig): Promise<OpenswapTaker> {

    const taker = Taker.init(
      config.dataDir ?? undefined,
      config.walletFileName ?? undefined,
      config.rpcConfig ?? undefined,
      config.controlPort ?? undefined,
      config.torAuthPassword ?? undefined,
      config.zmqAddr,
      config.password ?? undefined,
      config.nostrRelays ?? undefined,
      config.backendConfig ?? undefined,
      config.checkBlocklist ?? undefined,
      config.ldkServer ?? undefined,
    )
    return new OpenswapTaker(taker)
  }

  /** Checks the words and checksum of a seed phrase. Rejects if it is invalid. */
  static async validateSeedPhrase(phrase: string): Promise<void> {
    generatedValidateSeedPhrase(phrase)
  }

  /** Restores a wallet from an encrypted backup file. Rejects if the restore fails. */
  static async restoreWalletFromBackup(config: RestoreFromBackupConfig): Promise<void> {
    generatedRestoreWalletFromBackup(
      config.dataDir ?? undefined,
      config.walletFileName ?? undefined,
      config.backendConfig,
      config.backupFilePath,
      config.password,
      config.options ?? undefined,
    )
  }

  /** Restores a wallet from a seed phrase. Rejects if the restore fails. */
  static async restoreWalletFromSeedPhrase(config: RestoreFromSeedPhraseConfig): Promise<void> {
    generatedRestoreWalletFromSeedPhrase(
      config.dataDir ?? undefined,
      config.walletFileName,
      config.backendConfig,
      config.phrase,
      config.password,
      config.options ?? undefined,
    )
  }

  /**
   * Returns the wallet's seed phrase to show the user. Needs the wallet password
   * on every call. Show it once, then drop it. Never log or store it.
   */
  async getSeedPhrase(walletPassword: string): Promise<string> {
    return this.taker.getSeedPhrase(walletPassword)
  }

  /** Records that the user wrote the seed phrase down. */
  async confirmSeedBackup(walletPassword: string): Promise<void> {
    this.taker.confirmSeedBackup(walletPassword)
  }

  /** Stores the user's original seed phrase in a wallet that has none. */
  async attachSeedPhrase(walletPassword: string, phrase: string): Promise<void> {
    this.taker.attachSeedPhrase(walletPassword, phrase)
  }

  async isSeedBackedUp(): Promise<boolean> {
    return this.taker.isSeedBackedUp()
  }

  async dispose(): Promise<void> {
    const disposable = this.taker as unknown as { uniffiDestroy?: () => void }
    disposable.uniffiDestroy?.()
  }

  async syncOfferbookAndWait(): Promise<void> {
    this.taker.syncOfferbookAndWait()
  }

  async fetchOffers(): Promise<OfferBook> {
    return this.taker.fetchOffers()
  }

  async pollMaker(address: string): Promise<MakerOfferCandidate> {
    return this.taker.pollMaker(address)
  }

  async syncAndSave(): Promise<void> {
    this.taker.syncAndSave()
  }

  async getBalances(): Promise<Balances> {
    return this.taker.getBalances()
  }

  async getNextExternalAddress(addressType: AddressType): Promise<Address> {
    return this.taker.getNextExternalAddress({ addrType: addressType })
  }

  async prepareOpenswap(swapParams: SwapParams): Promise<string> {
    return this.taker.prepareOpenswap(swapParams)
  }

  async startOpenswap(swapId: string): Promise<SwapReport> {
    return this.taker.startOpenswap(swapId)
  }

  async lightningSwapIn(params: LnSwapParams): Promise<LnSwapReport> {
    return this.taker.lightningSwapIn(params)
  }

  async lightningSwapOut(params: LnSwapParams): Promise<LnSwapReport> {
    return this.taker.lightningSwapOut(params)
  }

  async lightningSwapRouted(params: LnRoutedSwapParams): Promise<LnRoutedSwapReport> {
    return this.taker.lightningSwapRouted(params)
  }

  async listLightningSwaps(): Promise<LnSwapStatus[]> {
    return this.taker.listLightningSwaps()
  }

  static async listLightningSwapsFromFile(
    walletPath: string,
    walletPassword: string,
  ): Promise<LnSwapStatus[]> {
    return generatedListLightningSwapsFromFile(walletPath, walletPassword)
  }

  async recoverLightningSwaps(): Promise<string[]> {
    return this.taker.recoverLightningSwaps()
  }
}
