const mockSetupLogging = jest.fn()
const mockInit = jest.fn()
const mockValidateSeedPhrase = jest.fn()
const mockRestoreFromBackup = jest.fn()
const mockRestoreFromSeedPhrase = jest.fn()
const mockListLightningSwapsFromFile = jest.fn()
const mockNativeTaker = {
  uniffiDestroy: jest.fn(),
  syncOfferbookAndWait: jest.fn(),
  fetchOffers: jest.fn(),
  pollMaker: jest.fn(),
  syncAndSave: jest.fn(),
  getBalances: jest.fn(),
  getNextExternalAddress: jest.fn(),
  prepareOpenswap: jest.fn(),
  startOpenswap: jest.fn(),
  getSeedPhrase: jest.fn(),
  confirmSeedBackup: jest.fn(),
  attachSeedPhrase: jest.fn(),
  isSeedBackedUp: jest.fn(),
  lightningSwapIn: jest.fn(),
  lightningSwapOut: jest.fn(),
  lightningSwapRouted: jest.fn(),
  listLightningSwaps: jest.fn(),
  recoverLightningSwaps: jest.fn(),
}

jest.mock(
  '../../src/NativeOpenswapReactNative',
  () => ({
    __esModule: true,
    default: { installRustCrate: jest.fn(() => true) },
  }),
  { virtual: true },
)

jest.mock(
  '../../src/generated/openswap',
  () => ({
    __esModule: true,
    default: {},
    setupLogging: mockSetupLogging,
    validateSeedPhrase: mockValidateSeedPhrase,
    restoreWalletFromBackup: mockRestoreFromBackup,
    restoreWalletFromSeedPhrase: mockRestoreFromSeedPhrase,
    listLightningSwapsFromFile: mockListLightningSwapsFromFile,
    Taker: { init: mockInit },
  }),
  { virtual: true },
)

import { AddressType, OpenswapTaker } from '../../src'

describe('React Native public API contract', () => {
  beforeEach(() => {
    jest.clearAllMocks()
    mockInit.mockReturnValue(mockNativeTaker)
  })

  test('exposes only the supported wallet address types', () => {
    expect(AddressType).toEqual({ P2WPKH: 'P2WPKH', P2TR: 'P2TR' })
  })

  test('forwards every initialization option in canonical FFI order', async () => {
    const rpcConfig = {
      url: 'http://node:8332',
      username: 'alice',
      password: 'secret',
      walletName: 'wallet',
    }
    const backendConfig = { kind: 'electrum', url: 'ssl://electrum.example:50002' }
    const ldkServer = { serverUrl: 'localhost:3536', apiKeyPath: '/tmp/ldk/api_key' }

    await OpenswapTaker.init({
      dataDir: '/tmp/taker',
      walletFileName: 'wallet.json',
      rpcConfig,
      controlPort: 9051,
      torAuthPassword: 'tor-secret',
      zmqAddr: 'tcp://node:28332',
      password: 'wallet-secret',
      nostrRelays: ['ws://relay.example'],
      backendConfig,
      checkBlocklist: true,
      ldkServer,
    })

    expect(mockInit).toHaveBeenCalledWith(
      '/tmp/taker',
      'wallet.json',
      rpcConfig,
      9051,
      'tor-secret',
      'tcp://node:28332',
      'wallet-secret',
      ['ws://relay.example'],
      backendConfig,
      true,
      ldkServer,
    )
  })

  test('normalizes optional values and forwards every wrapper method', async () => {
    mockNativeTaker.getBalances.mockReturnValue({ spendable: 50_000n })
    mockNativeTaker.getNextExternalAddress.mockReturnValue({ addr: 'bc1qexample' })
    mockNativeTaker.prepareOpenswap.mockReturnValue('swap-1')
    mockNativeTaker.startOpenswap.mockReturnValue({ swapId: 'swap-1', status: 'SUCCESS' })

    await OpenswapTaker.setupLogging(null, 'info', true)
    const taker = await OpenswapTaker.init({ zmqAddr: 'tcp://node:28332' })
    await taker.syncOfferbookAndWait()
    await taker.syncAndSave()
    await expect(taker.getBalances()).resolves.toEqual({ spendable: 50_000n })
    await expect(taker.getNextExternalAddress(AddressType.P2TR)).resolves.toEqual({
      addr: 'bc1qexample',
    })
    const params = { protocol: 'Taproot', sendAmount: 50_000n, makerCount: 2 }
    await expect(taker.prepareOpenswap(params)).resolves.toBe('swap-1')
    await expect(taker.startOpenswap('swap-1')).resolves.toEqual({
      swapId: 'swap-1',
      status: 'SUCCESS',
    })
    await taker.dispose()

    expect(mockSetupLogging).toHaveBeenCalledWith(undefined, 'info', true)
    expect(mockInit).toHaveBeenCalledWith(
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
      'tcp://node:28332',
      undefined,
      undefined,
      undefined,
      undefined,
      undefined,
    )
    expect(mockNativeTaker.syncOfferbookAndWait).toHaveBeenCalledTimes(1)
    expect(mockNativeTaker.syncAndSave).toHaveBeenCalledTimes(1)
    expect(mockNativeTaker.getNextExternalAddress).toHaveBeenCalledWith({ addrType: 'P2TR' })
    expect(mockNativeTaker.prepareOpenswap).toHaveBeenCalledWith(params)
    expect(mockNativeTaker.startOpenswap).toHaveBeenCalledWith('swap-1')
    expect(mockNativeTaker.uniffiDestroy).toHaveBeenCalledTimes(1)
  })

  test('forwards seed phrase calls and restores with normalized options', async () => {
    mockNativeTaker.getSeedPhrase.mockReturnValue('abandon about')
    mockNativeTaker.isSeedBackedUp.mockReturnValue(true)
    const taker = await OpenswapTaker.init({ zmqAddr: 'tcp://node:28332' })

    await expect(taker.getSeedPhrase('wallet-secret')).resolves.toBe('abandon about')
    await taker.confirmSeedBackup('wallet-secret')
    await taker.attachSeedPhrase('wallet-secret', 'abandon about')
    await expect(taker.isSeedBackedUp()).resolves.toBe(true)
    expect(mockNativeTaker.getSeedPhrase).toHaveBeenCalledWith('wallet-secret')
    expect(mockNativeTaker.confirmSeedBackup).toHaveBeenCalledWith('wallet-secret')
    expect(mockNativeTaker.attachSeedPhrase).toHaveBeenCalledWith('wallet-secret', 'abandon about')

    await OpenswapTaker.validateSeedPhrase('abandon about')
    expect(mockValidateSeedPhrase).toHaveBeenCalledWith('abandon about')

    const backendConfig = { kind: 'electrum', url: 'ssl://electrum.example:50002' }
    await OpenswapTaker.restoreWalletFromSeedPhrase({
      walletFileName: 'restored',
      backendConfig,
      phrase: 'abandon about',
      password: 'new-secret',
    })
    expect(mockRestoreFromSeedPhrase).toHaveBeenCalledWith(
      undefined,
      'restored',
      backendConfig,
      'abandon about',
      'new-secret',
      undefined,
    )

    const options = { birthday: 800_000n, bondHints: [{ index: 1, locktime: 900 }] }
    await OpenswapTaker.restoreWalletFromBackup({
      dataDir: '/tmp/taker',
      backendConfig,
      backupFilePath: '/tmp/backup.json',
      password: 'backup-secret',
      options,
    })
    expect(mockRestoreFromBackup).toHaveBeenCalledWith(
      '/tmp/taker',
      undefined,
      backendConfig,
      '/tmp/backup.json',
      'backup-secret',
      options,
    )
  })

  test('restore errors reject instead of resolving', async () => {
    mockRestoreFromSeedPhrase.mockImplementation(() => {
      throw new Error('Restore error: a passphrase is required')
    })
    await expect(
      OpenswapTaker.restoreWalletFromSeedPhrase({
        walletFileName: 'restored',
        backendConfig: { kind: 'rpc' },
        phrase: 'abandon about',
        password: '',
      }),
    ).rejects.toThrow('passphrase')
  })

  test('forwards Lightning swap and recovery calls to the generated bindings', async () => {
    const taker = await OpenswapTaker.init({ zmqAddr: 'tcp://node:28332' })
    const direct = { amountSat: 50_000n, minConfirmations: 1 }
    const routed = { amountSat: 75_000n, secondMaker: 'maker.onion:6102', minConfirmations: 2 }
    const inReport = { swapId: 'swap-in-id' }
    const outReport = { swapId: 'swap-out-id' }
    const routedReport = { swapId: 'routed-swap-id' }
    const pending = [{ swapId: 'pending-swap' }]
    const maker = {
      address: { address: 'maker.onion:6102' },
      offer: { lightning: { swapIn: true } },
    }
    mockNativeTaker.fetchOffers.mockReturnValue({ makers: [maker] })
    mockNativeTaker.pollMaker.mockReturnValue(maker)
    mockNativeTaker.lightningSwapIn.mockReturnValue(inReport)
    mockNativeTaker.lightningSwapOut.mockReturnValue(outReport)
    mockNativeTaker.lightningSwapRouted.mockReturnValue(routedReport)
    mockNativeTaker.listLightningSwaps.mockReturnValue(pending)
    mockListLightningSwapsFromFile.mockReturnValue(pending)
    mockNativeTaker.recoverLightningSwaps.mockReturnValue(['claim broadcast'])

    await expect(taker.fetchOffers()).resolves.toEqual({ makers: [maker] })
    await expect(taker.pollMaker('maker.onion:6102')).resolves.toEqual(maker)
    expect(mockNativeTaker.pollMaker).toHaveBeenCalledWith('maker.onion:6102')
    await expect(taker.lightningSwapIn(direct)).resolves.toEqual(inReport)
    await expect(taker.lightningSwapOut(direct)).resolves.toEqual(outReport)
    await expect(taker.lightningSwapRouted(routed)).resolves.toEqual(routedReport)
    await expect(taker.listLightningSwaps()).resolves.toEqual(pending)
    await expect(OpenswapTaker.listLightningSwapsFromFile('/tmp/wallet', 'password')).resolves.toEqual(pending)
    await expect(taker.recoverLightningSwaps()).resolves.toEqual(['claim broadcast'])
    expect(mockNativeTaker.lightningSwapIn).toHaveBeenCalledWith(direct)
    expect(mockNativeTaker.lightningSwapOut).toHaveBeenCalledWith(direct)
    expect(mockNativeTaker.lightningSwapRouted).toHaveBeenCalledWith(routed)
    expect(mockListLightningSwapsFromFile).toHaveBeenCalledWith('/tmp/wallet', 'password')
  })
})
