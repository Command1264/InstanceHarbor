import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const read = path => readFileSync(new URL(path, import.meta.url), 'utf8')
const manifest = JSON.parse(read('../packaging/console-runtime.json'))
// The body of one NSIS function, found by its whole name (Prepare is not PrepareProbe).
const functionBody = (source, name) => {
  const start = source.split(/\r?\n/).findIndex(line => line === `Function ${name}`)
  assert.ok(start >= 0, `Function ${name}`)
  const text = source.split(/\r?\n/).slice(start).join('\n')
  return text.slice(0, text.indexOf('FunctionEnd'))
}

// native_console.rs checks the same pins through a Rust test.
test('packaging and installation pin the console runtime in packaging/console-runtime.json', () => {
  for (const script of ['../packaging/pack-windows.ps1', '../packaging/install-windows.ps1']) {
    const source = read(script)
    for (const [architecture, { files }] of Object.entries(manifest.architectures)) {
      for (const [name, { sha256 }] of Object.entries(files)) {
        assert.ok(source.includes(`'${name}' = '${sha256}'`), `${script} does not pin ${architecture} ${name}`)
      }
    }
  }
})

test('the runtime record names the official package and its x64 and ARM64 entries (#66)', () => {
  const { source, architectures } = manifest
  assert.match(source.url, /^https:\/\/api\.nuget\.org\/v3-flatcontainer\/microsoft\.windows\.console\.conpty\/1\.25\.260930003\//)
  assert.match(source.sha256, /^[0-9a-f]{64}$/)
  assert.ok(Number.isInteger(source.bytes) && source.bytes > 0)
  assert.deepEqual(Object.keys(architectures), ['x64', 'arm64'])
  assert.equal(architectures.x64.machine, 0x8664)
  assert.equal(architectures.arm64.machine, 0xAA64)
  for (const [architecture, folder] of [['x64', 'x64'], ['arm64', 'arm64']]) {
    const { files } = architectures[architecture]
    assert.deepEqual(Object.keys(files), ['conpty.dll', 'OpenConsole.exe'])
    assert.equal(files['conpty.dll'].entry, `runtimes/win-${folder}/native/conpty.dll`)
    assert.equal(files['OpenConsole.exe'].entry, `build/native/runtimes/${folder}/OpenConsole.exe`)
  }
  const docs = read('../docs/windows-distribution-licenses.md')
  for (const value of [source.url, source.sha256]) assert.ok(docs.includes(value), `the distribution guide lacks ${value}`)
})

test('stable versions are distributions for the ZIP and Setup', () => {
  const pack = read('../packaging/pack-windows.ps1')
  assert.ok(pack.includes(String.raw`$distribution = $Version -ceq '1.0.0-rc2' -or $Version -cmatch '^\d+\.\d+\.\d+$'`))
  const setup = read('../packaging/pack-windows-setup.ps1')
  assert.doesNotMatch(setup, /\/DVERSION=1\.0\.0-rc2/)
  assert.match(setup, /!\$prepared\.nativeConsoleRuntime/)
})

test('a 1.0 package and a release build refuse to ship without the tier-1 console', () => {
  assert.match(read('../packaging/pack-windows.ps1'), /\$consoleNames\.Count -ne 2 -and \$Version -notlike '1\.0\.0-rc\*'/)
  assert.match(read('../packaging/build-product.ps1'), /elseif\(\$Release\)\{\s*throw/)
})

test('the retired workspace switch file is gone', () => {
  for (const path of ['../src-tauri/src/windows.rs', '../src-tauri/src/presentation.rs']) {
    assert.doesNotMatch(read(path), /native-console\.enabled"\)\.(is_file|exists)\(\)|console_marker/, path)
  }
})

test('stable executables need no Visual C++ Redistributable', () => {
  for (const target of ['x86_64', 'aarch64']) {
    const pattern = String.raw`\[target\.${target}-pc-windows-msvc\]\s*rustflags = \["-C", "target-feature=\+crt-static"\]`
    assert.match(read('../.cargo/config.toml'), new RegExp(pattern), target)
  }
  const pack = read('../packaging/pack-windows.ps1')
  assert.ok(pack.includes(String.raw`Where-Object { $_ -match '^(vcruntime|msvcp)\d' }`))
  assert.doesNotMatch(read('../packaging/windows-setup.nsi'), /VC_RUNTIME|vc_redist/i)
})

test('Setup checks WebView2 on every run and compares the installed version', () => {
  const setup = read('../packaging/windows-setup.nsi')
  const init = functionBody(setup, 'Prepare')
  // Before any installed-version branch, so an update or repair also checks it.
  assert.ok(init.indexOf('Call RequireWebView2') < init.indexOf('ReadRegStr $1 HKCU "${UNINSTALL_KEY}"'))
  assert.match(init, /Call CompareVersions/)
  assert.match(init, /\$\(DowngradeAsk\)" \/SD IDNO/)
  for (const name of ['WebView2Missing', 'UpdateAsk', 'RepairAsk', 'DowngradeAsk', 'InUse']) {
    for (const language of ['LANG_TRADCHINESE', 'LANG_ENGLISH']) {
      assert.ok(setup.includes(`LangString ${name} ${'$'}{${language}}`), `${name} ${language}`)
    }
  }
  // x64 and ARM64 Evergreen Standalone Installers (#66).
  for (const link of ['linkid=2124701', 'linkid=2099616']) {
    assert.ok(setup.includes(link), link)
    assert.ok(read('../src-tauri/src/webview_runtime.rs').includes(link), link)
  }
})

test('Setup installs for the current user or for all users and keeps the registered scope (#38)', () => {
  const setup = read('../packaging/windows-setup.nsi')
  // Starts without administrator rights, so the GUI's update can start it with CreateProcess;
  // it asks for them (UAC) only for all users.
  assert.match(setup, /^RequestExecutionLevel user\r?$/m)
  assert.doesNotMatch(setup, /RequestExecutionLevel (admin|highest)/)
  assert.match(setup, /w "runas"/)
  // Both scopes register in the hive that SetShellVarContext selects.
  assert.doesNotMatch(setup, /WriteReg\w+ HKCU/)
  assert.match(setup, /ReadRegStr \$2 HKLM "\$\{UNINSTALL_KEY\}" "InstallLocation"/)
  // Workspaces stay in the user's own %LOCALAPPDATA%, also for all users.
  assert.match(setup, /!define WORKSPACE "\$UserData\\InstanceHarbor\\workspaces\\default"/)
  for (const name of ['ScopeTitle', 'ScopeCurrent', 'ScopeAll', 'ScopeNote', 'FolderTop', 'FolderInvalid', 'FolderNotEmpty',
    'FolderProtected', 'FolderNoAccess', 'FolderProfile', 'InstalledCurrent', 'InstalledAll', 'InstalledFolder', 'InstalledTwice',
    'ScopeUsage', 'ElevationDenied', 'ElevationFailed', 'WaitAllUsers']) {
    for (const language of ['LANG_TRADCHINESE', 'LANG_ENGLISH']) {
      assert.ok(setup.includes(`LangString ${name} ${'$'}{${language}}`), `${name} ${language}`)
    }
  }
})

test('the GUI checks WebView2 before it takes the single-instance lock', () => {
  const main = read('../src-tauri/src/main.rs')
  const check = main.indexOf('webview_runtime::ensure_available()')
  assert.ok(check > 0 && check < main.indexOf('gui_singleton::acquire()'))
})

test('the WebView2 prompt and Setup default to English unless Traditional Chinese is chosen', () => {
  const setup = read('../packaging/windows-setup.nsi')
  assert.ok(setup.indexOf('MUI_LANGUAGE "English"') < setup.indexOf('MUI_LANGUAGE "TradChinese"'))
  assert.ok(setup.indexOf('StrCpy $LANGUAGE ${LANG_ENGLISH}') < setup.indexOf('Call DecideArchitecture'))
  for (const id of ['0x0404', '0x0C04', '0x1404']) assert.ok(setup.includes(`$0 = ${id}`), id)
  const prompt = read('../src-tauri/src/webview_runtime.rs')
  assert.match(prompt, /matches!\(ui_language, 0x0404 \| 0x0C04 \| 0x1404\)/)
  assert.match(prompt, /join\("preferences\.json"\)/)
})

test('Setup asks for its language on every run and applies it to every message (#149)', () => {
  const setup = read('../packaging/windows-setup.nsi')
  const body = name => functionBody(setup, name)
  const init = body('.onInit')
  // The display-language rule picks the default; the dialog offers both, never remembered.
  assert.ok(init.indexOf('!insertmacro DisplayLanguage') < init.indexOf('Call ChooseLanguage'))
  assert.match(body('ChooseLanguage'), /LangDLL::LangDialog .* A "English" \$\{LANG_ENGLISH\} "繁體中文" \$\{LANG_TRADCHINESE\} ""/)
  assert.doesNotMatch(setup, /MUI_LANGDLL_REGISTRY|MUI_LANGDLL_SAVELANGUAGE/)
  // /S shows no dialog; the copy with administrator rights takes the first copy's choice.
  assert.match(init, /IfSilent \+2\r?\n\s*Call ChooseLanguage/)
  assert.match(init, /\$\{GetOptions\} \$R9 "\/Lang=" \$0/)
  for (const elevate of ['"/Elevated /Lang=$LANGUAGE"', '"/AllUsers /Elevated /Lang=$LANGUAGE"', '"/AllUsers /Elevated /Continue /Lang=$LANGUAGE"']) {
    assert.ok(setup.includes(`StrCpy $R9 ${elevate}`), elevate)
  }
  // NSIS applies $LANGUAGE to messages only after .onInit, so no message box is shown there.
  assert.doesNotMatch(init, /MessageBox/)
  assert.match(init, /IfSilent 0 \+2\r?\n\s*Call Prepare/)
  assert.match(setup, /!define MUI_CUSTOMFUNCTION_GUIINIT GuiInit/)
  assert.match(body('GuiInit'), /Call Prepare/)
  // The uninstaller does not ask; it uses the display-language rule.
  assert.match(body('un.onInit'), /!insertmacro DisplayLanguage/)
})

test('Setup ends with a finish page that starts InstanceHarbor without administrator rights (#148)', () => {
  const setup = read('../packaging/windows-setup.nsi')
  const body = name => functionBody(setup, name)
  assert.ok(setup.indexOf('!insertmacro MUI_PAGE_INSTFILES') < setup.indexOf('!insertmacro MUI_PAGE_FINISH'))
  assert.match(setup, /!define MUI_FINISHPAGE_RUN_FUNCTION StartInstalled/)
  assert.doesNotMatch(setup, /MUI_FINISHPAGE_RUN_NOTCHECKED/)
  // Only after a completed installation, with the texts of what Setup did.
  assert.match(body('FinishPre'), /StrCmp \$Completed "1" \+2\r?\n\s*Abort/)
  for (const name of ['FinishInstalledTitle', 'FinishInstalled', 'FinishUpdatedTitle', 'FinishUpdated', 'FinishRepairedTitle',
    'FinishRepaired', 'FinishDowngradedTitle', 'FinishDowngraded', 'FinishRun']) {
    for (const language of ['LANG_TRADCHINESE', 'LANG_ENGLISH']) {
      assert.ok(setup.includes(`LangString ${name} ${'$'}{${language}}`), `${name} ${language}`)
    }
  }
  // The copy with administrator rights never starts it: it asks the first copy, which
  // starts the registered installation for all users with the signed-in user's rights.
  const start = body('StartInstalled')
  assert.ok(start.indexOf('SetErrorLevel ${EXIT_START_APP}') < start.indexOf('Exec '))
  assert.match(start, /Exec '"\$WINDIR\\explorer\.exe" "\$\{SHORTCUT\}"'/)
  assert.match(body('StartAfterElevated'), /ReadRegStr \$1 HKLM "\$\{UNINSTALL_KEY\}" "InstallLocation"/)
  assert.match(body('ElevateAndQuit'), /Call StartAfterElevated\r?\n\s*SetErrorLevel \$R0/)
  assert.match(body('ScopeLeave'), /Call StartAfterElevated\r?\n\s*SetErrorLevel \$R0/)
})

test('Setup refuses the wrong architecture, warns under emulation and records its own (#66)', () => {
  const setup = read('../packaging/windows-setup.nsi')
  const init = functionBody(setup, 'Prepare')
  assert.match(init, /Call DecideArchitecture/)
  // The emulation question comes once, before elevation and before the WebView2 check.
  assert.ok(init.indexOf('$(EmulatedAsk)') < init.indexOf('Call RequireWebView2'))
  assert.match(init, /"\$\(EmulatedAsk\)" \/SD IDYES/)
  assert.match(init, /ReadRegStr \$R5 SHCTX "\$\{UNINSTALL_KEY\}" "Architecture"/)
  assert.match(init, /"\$\(ArchSwitch\)" \/SD IDOK/)
  assert.match(setup, /WriteRegStr SHCTX "\$\{UNINSTALL_KEY\}" "Architecture" "\$\{ARCH\}"/)
  for (const name of ['NeedX64', 'NeedArm64', 'EmulatedAsk', 'ArchSwitch']) {
    for (const language of ['LANG_TRADCHINESE', 'LANG_ENGLISH']) {
      assert.ok(setup.includes(`LangString ${name} ${'$'}{${language}}`), `${name} ${language}`)
    }
  }
  // The package manifest decides the architecture that Setup is built for.
  assert.match(read('../packaging/pack-windows-setup.ps1'), /"\/DARCH=\$architecture"/)
})

test('release file names carry the architecture that the GUI update looks for (#66)', () => {
  assert.ok(read('../packaging/pack-windows.ps1').includes('$releaseName = "InstanceHarbor-$Version-windows-$Architecture.zip"'))
  assert.ok(read('../packaging/pack-windows-setup.ps1').includes('$releaseName="InstanceHarbor-$($prepared.version)-windows-$architecture-setup.exe"'))
  const update = read('../src-tauri/src/app_update.rs')
  assert.ok(update.includes('("windows", "x86_64", "windows-x64"), ("windows", "aarch64", "windows-arm64")'))
})
