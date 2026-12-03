# InstanceHarbor Windows 1.5.1

新候選使用 `packaging/build-product.ps1` 建置並核對內嵌 Vite 資產；`scripts/launch-product.ps1` 只開啟本次已核對的隔離 Agent 工作區。

本專案是 Windows 第一版功能候選。Vue／Tauri 與 PowerShell 呼叫的 Rust CLI 使用相同的 Rust 管理入口。分開執行的 Rust Host 持有 Java 的標準輸入與日誌。GUI 或 CLI 退出後，Host 仍能持有原程序。重新核對使用 run ID、PID、Windows 程序建立時間和本機 TCP 監聽者。正常停止經有期限的 Named Pipe，驗證雙方程序身分。重啟需先確認原 Java 和 Host 退出、正常結束且埠已釋放。

## 建置與隔離驗證

`packaging/build-product.ps1` 經 `packaging/resolve-npm.ps1` 在 PATH 上尋找 npm，`npm.cmd`（官方安裝）與 `npm.exe`（mise 等版本管理工具的 shim）都可用；找不到時會提示安裝 Node.js 或檢查 PATH，腳本不會修改 PATH。解析邏輯的測試：`Invoke-Pester ./tests/resolve-npm.Tests.ps1`。

在 repository 根目錄執行下列命令。驗證腳本使用 SHA-256 核對 Paper 26.3 build 205 和 Mojang 依賴，唯讀取用既有 JAR 快取。所有新工作區和證據寫入根目錄的 .evidence。

```powershell
npm ci --offline
npm run build
cargo build --offline --locked --manifest-path src-tauri/Cargo.toml
./scripts/launch-acceptance.ps1
```

驗證器建立一台實例，驗證重試，移除管理登記，再重新匯入原目錄。它模擬其他程序占用埠，啟動 Paper 至 Done，關閉與重開原生 Tauri，從 GUI 發出重啟，最後經 CLI 正常停止並確認埠釋放。已驗證的工作區可直接用 scripts/launch-acceptance.ps1 開啟。啟動 GUI 本身只讀取清單。

## CI（GitHub Actions）

`.github/workflows/ci.yml` 在 PR 到 `develop` 與 push 到 `develop` 時執行，矩陣為 Windows x64（`windows-latest`，
`x86_64-pc-windows-msvc`）與 Windows ARM64（`windows-11-arm`，`aarch64-pc-windows-msvc`），兩者都在原生主機上建置與測試。
權限只有 `contents: read`，不使用 secret，不發行、不簽章、不合併。

步驟依序為：`npm ci`、`npx vue-tsc --noEmit`、`npx vite build`、`npx vite build --mode development-channel --outDir dist-dev`、
`node --test src/*.test.mjs`、`node --test scripts/*.test.mjs`、`cargo test --locked`、
`cargo test --locked --features development-channel`、`cargo clippy --locked --all-targets` 與基線比較，
最後是兩種架構各自的封裝檢查（#66，見下方「封裝檢查」）。
任一步失敗就停在該步；兩個平台各自跑完（`fail-fast: false`）。測試不重試，負載下不穩定的測試失敗時保留紀錄，另開 Issue 處理。

CI runner 與一般開發機有兩個差異，測試要能同時通過：

- 系統語言是英文。依系統語言顯示的文字（前端 `tr()`、Rust 的 `DisplayLanguage::System`），
  測試要自己固定語言或依目前語言判斷，不能假設是繁體中文。
- `TEMP` 是 8.3 短路徑（`C:\Users\RUNNER~1\...`）。開發版測試只豁免系統暫存資料夾內的測試工作區，
  而比對用的是長路徑，所以 workflow 先把 `TEMP`／`TMP` 展開成同一位置的長路徑。
  不要改指到 `RUNNER_TEMP`（`D:`）：x64 上「檔案被其他程序開啟」類測試會失敗。

版本固定：Rust `1.100.0`、Node.js `24.22.3`（皆已發布滿依賴冷卻期），第三方 Action 以 commit SHA 釘選並在註解寫版本。
固定 Rust 版本是為了讓新的 stable 不會帶入基線外的新 clippy lint。升級 Rust 時同一個 PR 一併重產基線。

### 封裝檢查（#66）

測試之後，每個架構各自：

1. 下載 NSIS 3.13 官方安裝程式與釘選的 ConPTY NuGet 套件，先比對 SHA-256（與
   [windows-distribution-licenses.md](windows-distribution-licenses.md) 及 `packaging/console-runtime.json` 相同）才使用。
   `windows-latest` 沒有 NSIS，`windows-11-arm` 只有舊版，所以兩邊都安裝 3.13 到 `RUNNER_TEMP`。
2. 執行 `tests/verify-windows-setup-version.ps1`（Setup 的版本、範圍、架構規則與 WebView2 偵測）。
3. 執行 `packaging/verify-ci-package.ps1 -Architecture <x64|arm64> -Install`：以 `build-product.ps1 -Release -Architecture`
   建置，用**佔位授權檔**產出 `InstanceHarbor-<版本>-windows-<架構>.zip` 與 `-setup.exe`，檢查 ZIP 的 `manifest.json`
   架構、ZIP 與 Setup（以 7-Zip 解開）內 `InstanceHarbor.exe`、`ihctl.exe`、`conpty.dll`、`OpenConsole.exe`
   的 PE Machine（x64 為 `0x8664`，ARM64 為 `0xAA64`），再在 runner 上靜默為目前使用者安裝、核對登錄的
   `Architecture`、執行 `ihctl --version`，最後靜默解除安裝。

這些檔案只是建置檢查，帶佔位授權檔，不是發行版：不上傳成 artifact，也不放到 Release。
`-Install` 會安裝與解除安裝，只在 CI runner 或 Windows Sandbox 這類用完即丟的環境使用。

### 發行安裝包（`release-packages.yml`）

`.github/workflows/release-packages.yml` 在 push 到 `release/**` 分支時執行，也可從 Actions 頁面手動執行
（`workflow_dispatch`）；PR 到 `develop` 若改到這個 workflow、`verify-ci-package.ps1` 或 `prepare-windows-notices.py`
也會執行，先證明改動可用。它用同一個 commit 在兩種原生 runner 上各產出一組可發布的安裝包，讓 x64 與 ARM64
的四個檔案都來自同一份原始碼。這個工作流程不跑測試：發版分支從已通過 `ci.yml` 的 `develop` 分出。

每個架構各自：

1. 安裝釘選的 Rust 與 `rust-docs` 元件（Rust 授權原文來自 `share/doc/rust`），確認 Python 3.11 以上。
2. 下載 NSIS 3.13、ConPTY NuGet 套件與 Windows Terminal 1.25.2733.0 x64 ZIP，各自比對釘選的 SHA-256。
3. 執行 `tests/verify-windows-setup-version.ps1`。
4. `cargo fetch --locked --target <三元組>` 後以 `packaging/prepare-windows-notices.py --target <三元組>`
   產生**正式授權檔**（ARM64 的 Cargo 依賴與 x64 不同，所以各自產生）。
5. 執行 `packaging/verify-ci-package.ps1 -NoticeDirectory <授權檔資料夾> -Install`：建置、檢查、靜默安裝與解除安裝。
6. 把 ZIP 與 Setup 上傳成 artifact `InstanceHarbor-windows-<架構>`（保留 30 天），檔案大小與 SHA-256 寫在執行摘要。
7. 把這次建置的 `InstanceHarbor.exe`、`ihctl.exe` 與 PDB 上傳成 artifact `InstanceHarbor-windows-<架構>-symbols`（保留 7 天）。
   上傳前 `verify-ci-package.ps1` 核對索引中兩個執行檔的 SHA-256 與 ZIP 內的相同。見「PDB 保存位置」。

它不打 tag、不建 Release、不簽章。維護者下載兩個 artifact，核對執行摘要的 SHA-256，再把四個檔案附到 GitHub Release。
同時在 7 天內執行 `packaging/save-ci-symbols.ps1 -Run <執行 ID>`，把兩個架構的 PDB 存到本機（PDB artifact 不附到 Release）。
ARM64 安裝包仍要在 ARM64 實機上啟動伺服器驗收，runner 只做靜默安裝。

### clippy 基線

`develop` 仍有既有的 clippy 警告，CI 不用 `-D warnings`，改為比較 `src-tauri/clippy-baseline.json`：
`scripts/clippy-baseline.mjs` 讀取 `cargo clippy --message-format=json` 的輸出，以「lint 與檔案」計算警告數，
同一位置在 lib 與測試目標重複回報只算一次。某組 lint 與檔案的數量超過基線就失敗；計數不看行號，
所以改動造成既有警告換行不會失敗。數量比基線少時只提示，修掉警告後請重產基線讓它跟著降低：

```powershell
cd src-tauri
cargo clippy --locked --all-targets --message-format=json > ../clippy.json
cd ..
node scripts/clippy-baseline.mjs check clippy.json
node scripts/clippy-baseline.mjs write clippy.json
Remove-Item clippy.json
```

`check` 只比較，`write` 以目前輸出覆寫基線檔；只在警告減少或升級 Rust 時執行 `write`，並在 PR 說明原因。

### 在本機重現

在 repository 根目錄依序執行（離線環境另加 `--offline`，Cargo 需能讀到已下載的 crate）：

```powershell
npm ci
npx vue-tsc --noEmit
npx vite build
npx vite build --mode development-channel --outDir dist-dev
node --test src/*.test.mjs
node --test scripts/*.test.mjs
cd src-tauri
cargo +1.100.0 test --locked
cargo +1.100.0 test --locked --features development-channel
cargo +1.100.0 clippy --locked --all-targets --message-format=json > ../clippy.json
cd ..
node scripts/clippy-baseline.mjs check clippy.json
```

`cargo test` 與 `clippy` 需要先建好 `dist/` 與 `dist-dev/`，因為 Tauri 會在編譯時嵌入前端資產。
本機沒有 `1.100.0` 工具鏈時可省略 `+1.100.0`，但較新的 clippy 可能多出基線外的 lint，結果以 CI 為準。
ARM64 只在 CI 驗證，本機不需安裝 `aarch64-pc-windows-msvc` 目標。

## 驗收步驟

1. 關閉可能仍開著的 2.0 驗收視窗，執行 scripts/launch-acceptance.ps1。選取 paper-agent，應顯示已停止。
2. 點啟動，應先看到原位處理回饋，接著出現 run 和監聽 PID。關閉並重新開啟 GUI，核對同一個 run。
3. 點重新啟動。正常停止並啟動成功後，核對 run 已變更。點工作紀錄確認可查到作業。
4. 最後點正常停止，確認清單回到已停止。如果出現工作階段未確認或停止逾時，保留現場並回報畫面與工作 ID。

## 腳本位置

repository 根目錄只放專案設定、Vite 入口（`index.html`、`console.html`）與說明文件。腳本依用途分開放（#97）：

| 資料夾 | 內容 |
| --- | --- |
| `packaging/` | 建置、核對與封裝：`build-product.ps1` 與它呼叫的 `resolve-npm.ps1`、`verify-no-local-paths.ps1`、`verify-app-icon.ps1`、`provision-console-runtime.ps1`、`save-release-symbols.ps1`；ConPTY 釘選紀錄 `console-runtime.json`；開發版圖示 `generate-development-icons.py`；發行封裝 `pack-windows.ps1`、`install-windows.ps1`、`pack-windows-setup.ps1`、`prepare-windows-notices.py`；CI 的封裝檢查 `verify-ci-package.ps1`；Setup 的 NSIS 腳本 `windows-setup.nsi` 與 `windows-setup-*.nsh`；ZIP 內附的 `WINDOWS-GETTING-STARTED.txt`；上游授權原文 `windows-upstream-notices/`。 |
| `scripts/` | 啟動與維運：`launch-development.ps1`（`npm run dev`）、`launch-acceptance.ps1`、`launch-product.ps1`。 |
| `tests/` | 自動化測試的輔助檔與量測腳本，例如 `controlled-server.rs`、`verify-windows-setup-version.ps1`、`measure-*.ps1`。 |
| `tests/acceptance/` | 需要真實程序、原生視窗或伺服器 JAR 的手動驗收腳本，見下一節。 |
| `src/vendor/xterm/` | 原生後台視窗載入的 xterm.js 與 Unicode graphemes add-on，以及兩者的授權檔。 |

腳本都以自己的位置找 repository 根目錄，可以從任何目前目錄執行。`scripts/launch-development.ps1` 的自動工作區仍以 checkout 根目錄計算，搬移前後使用同一個工作區。

## 手動驗收腳本（tests/acceptance/）

這些腳本不在 CI 執行。它們啟動真實的 ihctl、Host、Manager 或 GUI，只寫入指定的新證據資料夾或 checkout 根目錄的 `.evidence/`。需要伺服器 JAR 的腳本以 SHA-256 核對輸入，只讀取既有快取，不下載。執行檔預設取 `src-tauri/target/debug`，可用 `-BinaryDirectory` 指定。

| 腳本 | 驗證內容 | 必要輸入與注意事項 |
| --- | --- | --- |
| `verify-agent-profile.ps1` | Agent 建服設定組：以 `create` 建立、自動連接埠、重送、啟動、Manager 連線與錯誤設定組的拒絕 | Paper 26.3、Mojang 依賴、Spigot、LuckPerms 與舊版 LuckPerms JAR |
| `verify-agent-rebuild.ps1` | 以 `create` 的 `replace` 用新版核心重建 Agent 實例並封存原始資料 | 新舊 Paper、Vanilla、LuckPerms JAR |
| `verify-core-prefetch.ps1` | 核心檢查更新、安裝最新版與還原 | Paper JAR、Mojang 依賴；`-Contact` 是查詢官方 API 時附上的聯絡資訊，會連線到 PaperMC |
| `verify-world-live.ps1` | 綁定目前 run 的即時世界變更 | Paper 26.3 或 Folia 26.1.2（`-Profile`）、Mojang 依賴 |
| `verify-batch-import.ps1 -ManagementFolders` | 新增管理資料夾：原生資料夾選擇器、預覽、回條與逐列導覽 | Java、Paper、Mojang、Velocity 與 Paper 依賴；呼叫同資料夾的 `verify-batch-import-window.mjs` 與 `verify-management-folder-picker.ps1`。不加 `-ManagementFolders` 的模式操作已移除的批次匯入對話框，目前無法通過 |
| `verify-native-console.ps1 -Mode Fixture` | 原生後台視窗（xterm）的顯示與輸入；先核對 `-Runtime` 的 ConPTY 雜湊 | 證據資料夾必須是 `.evidence/native-console-<id>`；呼叫 `verify-resident-manager.ps1 -PrepareOnly` 與 `verify-native-console-window.mjs`。`-Mode Paper` 依賴已不存在的 `verify-resident-paper.ps1`，目前無法使用。已知問題：fixture 輸出 `Done` 後狀態沒有轉為 Listening，腳本在等待 150 秒後以 `ConPTY server not ready` 失敗 |
| `verify-resident-manager.ps1` | 常駐 Manager、批次作業與故障注入（`-Fault`、`-MissingReceipt`、`-BatchLifecycle`） | 以 `tests/controlled-server.rs` 編譯測試替身，不需要伺服器 JAR；`-BatchLifecycle` 載入同資料夾的 `verify-batch-lifecycle.ps1` |
| `verify-resident-batch-window.mjs` | GUI 的全部操作、多選重新啟動與重開後的工作紀錄 | 先執行 `verify-resident-manager.ps1 -PrepareOnly -Evidence <資料夾>`，再執行 `node tests/acceptance/verify-resident-batch-window.mjs <同一資料夾>` |
| `verify-recovery-pin.ps1` | 復原金鑰移除後的控制規則（#96 第 2 階段） | 測試替身；`-LegacyBinaryDirectory` 指定 1.1.0 以前的建置以驗證舊版綁定金鑰的 run |
| `verify-windows-package.ps1` | 便攜安裝器以真實執行檔與空工作區安裝、更新與回退 | `-FixtureRoot` 必須是新資料夾；舊版套件需同時提供 `-LegacyPackageSha256` |
| `verify-windows-setup-scope.ps1` | Setup 的兩種安裝範圍（#38），在 Windows Sandbox 內，含 UAC | 已核對的發行版 ZIP、NSIS 3.13、測試替身 `-FakeServer`；`-Evidence` 必須是新資料夾。見「安裝範圍與位置」 |

## 系統匣

- 系統匣圖示屬於常駐 Manager（`ihctl.exe WORKSPACE manager-serve`），不屬於 GUI：Manager 在，圖示就在；Manager 結束，圖示跟著消失。
  GUI、CLI 或 Agent 啟動 Manager 時都會出現圖示，但不會開啟 GUI 視窗。
- GUI 啟動後每 5 秒向自己工作區的 Manager 登記（`gui-attach`，只接受同一安裝的 GUI 程序），Manager 不在時會先啟動它。
  所以 GUI 開著時一定有圖示；Manager 中途被結束，下一次登記會再啟動它。
  登記連續失敗時，間隔依序拉長為 10、20、40 秒，最長 60 秒，成功一次就回到 5 秒（`src-tauri/src/manager_attach.rs`）。
  這樣 Manager 一直啟動失敗時，每個 GUI 每分鐘最多再啟動它一次。
- 一個工作區最多一個圖示。開發版的提示文字以「InstanceHarbor Dev — <工作區資料夾名稱>」開頭，同時有多個工作區時可以分辨。
- 圖示註冊時不帶提示文字，Manager 隨即補上。Windows 11 會把註冊時的提示文字當成圖示名稱，提示文字改變後
  名稱會變成「註冊時的文字 目前的文字」，產品名稱因此重複。現在名稱開頭多一個空白，不影響顯示。
- 滑鼠停在圖示上會顯示執行中的伺服器台數，右鍵選單第一行也會顯示（每 5 秒更新，算法與清單的「可停止」相同）。
  選單文字依「語言與外觀」的語言設定。
- 左鍵點圖示，或右鍵選「開啟 InstanceHarbor」，會以這個工作區開啟 GUI；GUI 已在執行時則叫回它的視窗。
- 右鍵選「結束」會結束 Manager，並關閉已登記的 GUI 視窗與伺服器後台視窗。伺服器與 Host 是獨立程序，會繼續執行。
  還有批次工作或核心更新在進行時，Manager 不結束，改為跳出說明，請等工作完成後再結束；這與 `manager-exit` 回報
  `ManagerHasActiveWork` 的條件相同。
  只要有伺服器不是「已停止」（包含啟動中、工作階段未定，或狀態讀不到），會先跳出確認（預設為「否」）。
  其中開啟自動重啟的伺服器會另外說明：自動重啟由 Manager 執行，
  結束後這些伺服器當機或意外結束不會自動重啟，要等 Manager 下次啟動才恢復。按「是」後會再核對一次批次工作。
  CLI 的 `manager-exit` 不詢問，只套用批次工作的條件。
  CLI 的 `app-exit` 與「結束」同一套流程（結束 Manager，關閉已登記的 GUI 視窗與伺服器後台視窗），同樣不詢問、只套用批次工作的條件；Setup 更新時使用它。
- 「結束」只關閉仍是原登記程序的 GUI：`gui-attach` 記下 PID、Windows 程序建立時間與 GUI 執行檔路徑，
  送出關閉訊息前重新核對三者。GUI 已結束、PID 被其他程序重用，或執行檔不同時略過並清掉紀錄，避免把關閉訊息送給無關程式。
- 「結束」失敗時，對話框顯示翻譯後的說明與 GUI 診斷紀錄資料夾；原始錯誤只以代碼寫入診斷紀錄（`manager-quit-failed`），不含路徑。
- 按 GUI 視窗的 X 會結束 GUI 程序，Manager 與圖示留著。原本的「關閉視窗時縮到系統匣」設定已移除。
- 快速開啟（#56，「語言與外觀」的「快速開啟」，`preferences.json` 的 `fastOpen`，預設關閉；關閉時不寫入檔案，舊版仍能讀取）：
  開啟後按 X 只隱藏主視窗（`src-tauri/src/fast_open.rs`），WebView2 設為不可見並暫停（`TrySuspend`），頁面依 `document.visibilityState`
  暫停所有背景輪詢（`src/page-visibility.ts`）。之後從系統匣、開始選單或捷徑開啟時，新 GUI 經具名事件（鎖名加 `-Show`）請常駐的 GUI 顯示視窗並恢復，
  頁面恢復時立即重讀一次。隱藏超過 30 分鐘自動結束（`gui-hidden-exit`）；開發版可用 `IH_DEV_FAST_OPEN_HIDE_MS` 縮短，只供測試。
  - 隱藏的視窗收不到 `WM_CLOSE`，所以「結束」與 `app-exit`（Setup 與應用程式內更新也經它關閉 GUI）另外對每個已核對的 GUI 設定它的結束事件
    （`Local\InstanceHarbor-GUI-Exit-<PID>`，`gui_singleton::signal_exit`），GUI 收到後記錄 `gui-exit-requested` 並結束。
  - 顯示過主視窗後才隱藏的 GUI 不會被 #117 的接手當成卡住。
  - 主視窗只由自己的程序顯示（#174）。Tao 記錄視窗是否可見，只在紀錄改變時才呼叫 `ShowWindow`。1.5.0 及更早的版本中，GUI 載入期間再開一次
    （例如連點系統匣圖示）時，後開的 GUI 會用 `ShowWindowAsync` 從外部顯示主視窗，Tao 的紀錄沒有更新，之後按 X 只暫停了 WebView2，
    視窗留在畫面上變成空白。現在後開的 GUI 只還原最小化的視窗並送出顯示請求（`gui_singleton::focus_existing`）；
    `present_window` 第一次一律呼叫 `show()`；隱藏後視窗仍可見時改用 Win32 隱藏並記錄 `gui-hide-fallback`。
    系統匣在系統的雙擊間隔內收到的多次左鍵點擊只開啟一次 GUI（`manager_tray::ClickGate`）。
  - 實測（12 核心測試機、空工作區）：冷啟動到首份清單畫出中位數約 830 ms；快速開啟下從系統匣重開 60–130 ms。GUI 與 WebView2 程序的私有記憶體顯示時約 200 MB、
    隱藏時約 165 MB（工作集約 380 MB → 50 MB）；隱藏時 GUI 程序 CPU 0%、頁面渲染程序約 0.1%，WebView2 主程序與 GPU 程序合計約單核 1%。
  - 量測與驗收：`tests/measure-gui-memory.ps1`（`-Hide -Reopen`）與 `tests/verify-fast-open.ps1`（重開、隱藏期限、系統匣「結束」、`app-exit`、關閉時的 X、載入期間連開多次後的 X）。
- 「結束」與 `app-exit` 只對 GUI 的應用程式視窗送 `WM_CLOSE`，略過工具視窗（`WS_EX_TOOLWINDOW`）。
  GUI 事件迴圈有一個可見的工具視窗（Tao 的「Thread Event Target」）負責接收結束請求；1.1.0 及更早的版本中它也會收到 `WM_CLOSE` 而被銷毀，
  GUI 收不到結束請求，每次都要等下面的看門狗 10 秒後才結束（#92）。
- 伺服器後台視窗是另一個 GUI 程序（`native-console`），不向 Manager 登記：按它的 X 只隱藏視窗，隱藏的視窗也收不到 `WM_CLOSE`。
  所以「結束」與 `app-exit` 改經後台自己的 Named Pipe（只接受同一安裝的 `ihctl.exe`）送出結束要求，後台程序隨即結束（#114）。
  Manager 先拒絕新的請求（`ManagerExiting`，包含會重新開啟後台的 `console-open`），再通知 GUI 與後台，通知完成後才結束。
  後台不在時直接略過；後台沒有確認時只寫入診斷紀錄（`console-viewer-quit`），Manager 照常結束。
  每台伺服器的後台由它的 Host 持有，後台程序結束不影響伺服器；之後開啟 GUI 再按「後台」會重新開啟分頁。
  獨立主控台視窗（後台元件無法使用時的備用方式，見「伺服器後台」）屬於 Host，「結束」不會關閉它：關閉它會立即停止伺服器。
- 伺服器停止（或被新的 run 取代）時，後台的分頁自動關閉；最後一個分頁關閉時後台程序結束。前端判斷在 `src/console-session.js`，
  分頁與結束條件在 `console_viewer.rs` 的 `Tabs::close`，兩者都有回歸測試。
- 後台確認視窗已顯示才回報「開啟後台」成功：後台視窗的頁面第一次向後台程序取分頁後，後台才算就緒（`Tabs::take_pending`）。
  就緒前收到的分頁先排隊，回覆帶 `ready:false`；Manager 的 `console-open` 最多等 2 秒（GUI 對 Manager 的單次請求期限是 3 秒），
  仍未就緒時回報 `ConsoleViewerStarting`（分頁仍排隊，就緒後自動顯示），沒有後台回應時回報 `ConsoleViewerUnavailable`，
  GUI 顯示對應的說明（`src/console-open-error.ts`），不再靜默成功。
  後台建立視窗失敗，或啟動 20 秒內頁面沒有取過分頁時，寫入 GUI 診斷紀錄 `console-viewer-start-failed`
  （`error.code` 例如 `WebView2EnvironmentFailed`、`ConsoleViewerStartupDeadline`）並結束程序，下次「開啟後台」會重新啟動後台。
  過去 Tauri setup 的錯誤要等下一則視窗訊息才會讓程序結束，沒有視窗的後台收不到訊息，會一直留著並對每次 `console-open` 回報成功。
  就緒之後，後台監看自己 WebView2 的 `ProcessFailed`：瀏覽器程序結束、頁面的 renderer 結束或停止回應時（`webview_start::page_lost`），
  寫入 `console-viewer-page-lost`（`kind`、`reason`、`exitCode`）並結束程序，下次「開啟後台」重新啟動後台；伺服器留在 Host 繼續執行。
  WebView2 會自行重啟的 GPU、utility 等程序不算。Windows 拒絕啟動後台程式（防毒軟體、AppLocker 等）時，
  `console-open` 回報 `ConsoleViewerLaunchFailed (<Windows 錯誤>)`，GUI 顯示對應說明。
- 一次 `console-open` 最多啟動一個後台程序（#170，`console_viewer::connect`）。Named Pipe 沒有回應但後台的 lease 仍在時
  （後台正在關閉，或 Pipe 正在處理另一個請求），先等待而不啟動新的後台；啟動後，Manager 保留該程序的 handle 並讀取結束碼，
  不再重複啟動。後台以 0 結束（lease 已被其他後台取得）時繼續等待那個後台回應；以其他結束碼結束時立即回報 `ConsoleViewerUnavailable`。
- 後台程序找不到 WebView2 Runtime 時不顯示對話框（GUI 本身仍顯示對話框與下載引導），寫入 GUI 診斷紀錄
  `console-viewer-webview2-missing` 後以專用結束碼 `VIEWER_WEBVIEW2_MISSING_EXIT` 立即結束；`console-open` 讀到這個結束碼時回報
  `ConsoleViewerWebView2Missing`，GUI 說明需要安裝 WebView2 Runtime。過去後台停在對話框上，沒有 lease 也沒有 Pipe，
  每按一次「開啟後台」就多出 1 到 2 個對話框與停住的後台程序。
  重現方式：只讓 Manager（以及它啟動的後台）的環境帶有指向不存在資料夾的 `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`，再按「開啟後台」。
- 結束看門狗：主視窗關閉後，GUI 暫停向 Manager 登記，避免重新啟動使用者剛結束的 Manager。
  10 秒後程序仍在、且已沒有任何可見視窗時，記錄 `gui-exit-watchdog` 並直接結束程序；仍有可見視窗代表關閉被取消，看門狗解除。
  開發版可設定環境變數 `IH_DEV_HANG_ON_EXIT=1` 啟動 GUI，讓程序在結束時卡住，用來驗證看門狗。
- 啟動卡住的 GUI（#117，`src-tauri/src/startup_guard.rs`）：取得單一 GUI 鎖的 GUI 會在具名共享記憶體（鎖名加 `-Owner`）
  公布自己的 PID、Windows 程序建立時間、工作區與「是否已顯示過主視窗」。
  - 新開的 GUI 拿不到鎖時讀這份紀錄。持有者是同一個執行檔（同一安裝）、建立時間相符、同一工作區，已啟動超過 15 秒卻從未顯示主視窗時，
    新 GUI 經具名事件（鎖名加 `-Quit`）請它結束，2 秒內沒結束就強制結束，再取得鎖正常開啟，並記錄 `gui-takeover`（`ended` 為 `quit`／`terminated`）。
    不詢問使用者：舊 GUI 沒有視窗，沒有可遺失的內容。持有者在這段期間顯示了視窗時不結束它（`revealed`）。
  - 顯示過主視窗的 GUI 之後再隱藏（例如縮到系統匣）仍算已顯示，不會被當成卡住；沒有紀錄的舊版 GUI 照舊只叫回視窗。
  - 啟動期限：程序建立 20 秒後仍沒有顯示主視窗時，GUI 記錄 `gui-startup-deadline`（`stage` 是最後到達的啟動階段，
    `webview` 是下列 WebView2 事件），然後結束程序、釋放鎖。
  - WebView2 事件（`type` 為 `webview2`）：主視窗的 WebView2 環境由 InstanceHarbor 自己建立（`src-tauri/src/webview_start.rs`，
    選項與 wry 0.55 為預設 Tauri 視窗自建時相同），所以能分別記錄環境建立與控制項建立的開始、完成或失敗（HRESULT），並記錄 `ProcessFailed`（哪種程序結束、原因與結束代碼）。
  - 伺服器後台視窗程序與 GUI 共用同一個 WebView2 資料夾，也用同一個函式建立環境。同一資料夾上選項不同的第二個環境會被 WebView2 拒絕
    （`0x8007139F`）。1.2.0 到 1.4.0 的 GUI 自建環境時少了 wry 預設加入的 `--autoplay-policy=no-user-gesture-required`，
    所以 GUI 開著時，由 wry 建立環境的後台沒有視窗，「開啟後台」沒有任何反應。`webview_start.rs` 的測試鎖定瀏覽器參數，
    `main.rs` 的測試檢查後台使用同一個函式。
  - 開發版測試開關：環境變數 `IH_DEV_SIMULATE_WEBVIEW2=hang` 讓環境建立永遠不完成，`=hang-deaf` 再加上不理會接手的結束請求（驗證 2 秒後強制結束），`=exit` 在控制項建立後結束 WebView2 瀏覽器程序。
    GUI 讀取後立即從自己的環境移除，它啟動的 Manager 與之後從系統匣開啟的 GUI 不會繼承。正式版不編入。
  - 實測：`tests/verify-stuck-gui.ps1` 對兩種模擬分別檢查期限、15 秒後從系統匣開啟會接手、15 秒內開啟不會接手，以及正常顯示的 GUI 不會被結束。

  ```powershell
  ./tests/verify-stuck-gui.ps1 -Workspace (Join-Path $env:LOCALAPPDATA 'InstanceHarbor Dev/workspaces/agent-117')
  ```
- 結束計時：`tests/measure-gui-exit.ps1` 以 `app-exit`、系統匣「結束」、視窗關閉鈕三種方式反覆開關 GUI，記錄每次從送出到程序結束的時間，
  並檢查期間的 GUI 診斷紀錄沒有 `gui-exit-watchdog`。系統匣「結束」是對該工作區 Manager 的系統匣視窗送出選單命令（muda 依建立順序編號，「結束」為 1002）。

  ```powershell
  ./tests/measure-gui-exit.ps1 -Workspace (Join-Path $env:LOCALAPPDATA 'InstanceHarbor Dev/workspaces/agent-exit') -Runs 20
  ```
- 回退相容：`preferences.json` 仍保留舊的 `closeToTray` 值但不再使用。值為預設時不寫入檔案；若曾在 1.0.0 關閉此設定，
  回退到 `1.0.0-rc2` 前請先在 1.0.0 重新開啟並儲存，否則 rc2 無法讀取外觀設定。
- 圖示由 `tray-icon` 繪製，使用 tauri-build 嵌入每個執行檔的應用程式圖示（資源 32512；正式版藍色、開發版紅色，見「開發版紅色圖示」）。`muda` 需要 comctl32 第 6 版，
  執行檔已帶對應 manifest；程式庫的單元測試執行檔沒有，所以系統匣程式碼不編進測試建置。
  例外是處理視窗訊息的 `pump_messages`，它只用 user32，有自己的單元測試。
- 系統匣執行緒每 30 毫秒處理一次視窗訊息，每次最多 64 則（`PUMP_LIMIT`），剩下的留到下一次。
  這樣即使有訊息一直重新出現（例如沒有被處理掉的 `WM_PAINT`），執行緒也一定會回到等待並檢查是否該結束（#118）。

## Manager CPU 與堆疊（#118）

常駐 Manager 長時間占用 CPU 或不回應 GUI 時，先記錄 CPU 取樣，再擷取堆疊。兩者都不會暫停或改變 Manager。

### CPU 取樣

`tests/measure-manager-cpu.ps1` 讀取工作區的 `resident-manager.json` 找到 Manager，取樣指定秒數，
回報整個程序與最忙的幾個執行緒各用了多少「一個 CPU 核心」的百分比。一直沒有等待的執行緒會接近 100。

```powershell
./tests/measure-manager-cpu.ps1 -Workspace (Join-Path $env:LOCALAPPDATA 'InstanceHarbor/workspaces/default') -Seconds 10
```

記下 `busiest` 中執行緒的 ID（十進位），擷取堆疊後用來找對應的執行緒。

### 擷取堆疊

WinDbg（Microsoft Store 或 `winget install Microsoft.WinDbg`）附有命令列除錯器，執行別名是 `cdbX64`
（Windows SDK 的 Debugging Tools 則是 `cdb.exe`，參數相同）。
`-pv` 是非侵入式附加：只讀取程序的記憶體與執行緒狀態，不暫停 Manager，`qd` 離開時不結束它。
只對自己啟動、要調查的 Manager 執行。沒有 PDB 時最簡單的形式是 `cdbX64 -pv -p <PID> -c "~*k; qd"`。

```powershell
$manager = (Get-Content (Join-Path $env:LOCALAPPDATA 'InstanceHarbor/workspaces/default/resident-manager.json') -Raw | ConvertFrom-Json).pid
$symbols = '<專案資料夾>\artifacts\symbols'   # 見下一節「PDB 保存位置」
cdbX64 -pv -p $manager -y "srv*$symbols" -c ".lines -e; .reload /f ihctl.exe; ~*k; qd" > manager-stacks.txt
```

- `~*k` 列出每個執行緒的呼叫堆疊。輸出中每段以 `.  0  Id: 1a2b.3c4d` 開頭，點後面的十六進位是執行緒 ID；
  把取樣得到的十進位 ID 換成十六進位（PowerShell：`'{0:x}' -f 15428`）即可對照。
- 間隔 1 到 2 秒擷取兩三次。空轉的執行緒每次都在同一段程式附近；一直停在 `NtWaitFor*`、`ZwRemoveIoCompletion`、
  `NtDelayExecution` 的執行緒是在等待，不是空轉。
- `-y "srv*<資料夾>"` 指定保存 PDB 的資料夾；`.reload /f ihctl.exe` 立即載入相符的 PDB，`.lines -e` 讓每一層顯示
  `[原始檔 @ 行號]`。沒有相符的 PDB 時，InstanceHarbor 的位置只顯示 `ihctl+0x...` 位移，Windows 模組也只有匯出的函式名稱。
- 2026-11-26 以開發版 Manager 實測：附加前後 Manager 都在執行、沒有被暫停；10 個執行緒都列出，
  例如 pipe 執行緒停在 `host_pipe::serve_local`，主執行緒停在 `resident_manager.rs` 主迴圈的 `sleep`。
- 輸出含本機路徑（原始檔與 PDB 位置），回報到公開 Issue 前先移除。

### PDB 保存位置

PDB 是執行檔的除錯對照表：記錄機器碼位址對應的函式、原始檔與行號。執行不需要它，只在讀取堆疊時使用；
沒有相符的 PDB，堆疊只顯示 `ihctl+0x...` 位移。PDB 不 commit、不放進 ZIP 或 Setup、不附到 GitHub Release
（`packaging/pack-windows.ps1` 只收列出的檔名，也拒絕 `.pdb`）。本機建置的 PDB 含本機路徑，只留在建置的電腦。

- `packaging/build-product.ps1 -Release` 建置後呼叫 `packaging/save-release-symbols.ps1`，把 `InstanceHarbor.exe`、`ihctl.exe`
  與對應的 PDB 複製到符號資料夾，採 Windows 符號伺服器的目錄結構（`ihctl.pdb/<GUID><Age>/ihctl.pdb`、
  `ihctl.exe/<時間戳記><大小>/ihctl.exe`），所以同一個資料夾可以存放每個版本，`cdb` 會依執行檔自動找到相符的 PDB。
  `index.jsonl` 每行記錄版本、commit、SHA-256 與 PDB 鍵值。同一位置已有不同內容時腳本失敗，不覆寫。
- 預設位置是專案資料夾（放 `repo/` 與 `worktrees/` 的那一層）的 `artifacts/symbols`。
  以 `-SymbolDirectory` 或環境變數 `IH_SYMBOL_DIRECTORY` 改用其他資料夾；位置在 repository 或任何 worktree 內時腳本拒絕執行。
- 發行設定的 PDB 帶有函式名稱與行號（`Cargo.toml` 的 `[profile.release] debug = "line-tables-only"`）。
  MSVC 把除錯資訊放在 PDB，執行檔大小不變。
- 執行檔只記錄 PDB 的檔名：`build.rs` 對 MSVC 執行檔明確傳 `/PDBALTPATH:%_PDB%`（rustc 預設也會傳），
  `packaging/save-release-symbols.ps1` 發現執行檔記錄了絕對路徑時會失敗。
- 執行檔不得含建置電腦的資料夾路徑。標準程式庫與依賴套件的 panic 位置原本帶著
  `<使用者資料夾>\.rustup\...` 與 `<使用者資料夾>\.cargo\registry\...`（1.1.0 及更早的版本都有）。
  `packaging/build-product.ps1 -Release` 與 `-Development` 以 `--remap-path-prefix` 把 rustc sysroot、`CARGO_HOME` 與 checkout
  改寫成 `/rust`、`/cargo`、`/instanceharbor`（經 `CARGO_ENCODED_RUSTFLAGS`，路徑含空白也可以；它取代 `.cargo/config.toml`
  的 rustflags，所以同時帶上 `+crt-static`）。PDB 內的原始檔路徑也因此改寫，`cdb` 的 `.lines` 仍顯示檔名與行號。
- GUI 執行檔原本也含 checkout 的 `src-tauri` 絕對路徑：專案用 cargo 直接建置、沒有開 Tauri 的 `custom-protocol` feature，
  Tauri 因此把每次建置都當成 `tauri dev`，`generate_context!` 寫入設定檔所在資料夾。`Cargo.toml` 現在開啟這個 feature。
  本專案沒有 `devUrl`，所以頁面網址（`http://tauri.localhost`）、CSP 與內嵌的前端資產都與之前相同。
- `packaging/verify-no-local-paths.ps1 -Binary <exe>...` 以 ASCII 與 UTF-16LE 搜尋執行檔，找到含磁碟代號的 `.pdb` 路徑、checkout
  （repository、主 checkout 或任何 worktree）、使用者資料夾、`CARGO_HOME`、`RUSTUP_HOME` 或 rustc sysroot 時失敗。
  `packaging/build-product.ps1 -Release`／`-Development` 建置後與 `packaging/pack-windows.ps1` 封裝前都會執行；`packaging/pack-windows.ps1` 也拒絕任何 `.pdb`。
- **發行檔的 PDB 來自 CI**（#118）。1.2.0 起的發行檔由 `release-packages.yml` 在 runner 上建置；本機以 `-Release` 重建的 PDB
  與發布的執行檔不相符（`cdb` 依執行檔內的 GUID 比對），不能代用。所以 workflow 把 runner 上的符號資料夾上傳成
  `InstanceHarbor-windows-<架構>-symbols`，保留 7 天。這些 PDB 在 runner 上建置，不含維護者電腦的路徑。
  本專案原始碼公開，PDB 中的函式名稱與行號不會多透露什麼，但仍不附到 Release，下載後只存在本機。
- 發版時，在下載安裝包的同一天執行（需要已登入的 `gh`）：

  ```powershell
  ./packaging/save-ci-symbols.ps1 -Run <release-packages 的執行 ID>
  ```

  執行 ID 是該次執行網址 `.../actions/runs/<ID>` 的數字。腳本下載兩個架構的 PDB artifact 到暫存資料夾，交給
  `save-release-symbols.ps1 -Store` 匯入符號資料夾，再刪除暫存資料夾。匯入前逐一核對：執行檔的 SHA-256 與索引相同、
  它放在自己 PDB 鍵值的位置、PDB 的 SHA-256 與索引相同；任何一項不符就失敗，不複製任何檔案。同一次建置重複匯入不會重複寫索引。
- 已發布的 1.4.0 及更早的版本都沒有保存 PDB（1.2.0–1.4.0 的 artifact 只有安裝包），只能讀到 Windows 模組的函式名稱。

### 稽核結果

#118 檢查了 Manager、Host 與 GUI 的每個迴圈、輪詢、重試與等待，結果列在 PR 中。修正的項目：

- 系統匣執行緒每次最多處理 64 則視窗訊息（見「系統匣」）。
- 清單讀取（GUI 每 1.5 秒一次，經 Manager 唯一的 pipe 執行緒）不再每次重新計算無法辨識的核心 JAR 的 SHA-256；
  JAR 的大小、建立時間或修改時間改變時才重算。
- GUI 背景讀取清單時，上一次還沒完成就略過這一次，不再排在後面立刻執行。
- 核心預先下載的來源檢查失敗後 30 秒再試，不再每 3 秒重試。
- GUI 登記失敗時拉長間隔（見「系統匣」）。
- 1.4.0 之後的複查：GUI 關閉時，Manager 主執行緒每秒一次的「延後設定與世界指令」後備檢查，會對每台伺服器讀取登記、
  管理範圍與狀態。每台約 6 ms（多數花在路徑驗證），16 台停止中的伺服器就讓 Manager 維持約 5% 的 CPU。
  現在先檢查這台伺服器有沒有延後設定檔（`deferred-settings/`）、世界指令佇列或世界指令紀錄（`history/`），
  三者都不存在時略過；存在或無法確認時照舊完整檢查。正常停止與下次啟動前的套用流程沒有改變。

  | 開發版，16 台伺服器（其中 0 或 2 台執行中） | 修正前 | 修正後 |
  |---|---|---|
  | GUI 關閉 | 4.6–5.1%（主執行緒 3.7–4.3%），約 220 次讀取／秒 | 1.5–2.2%（主執行緒 0.7–1.4%），約 80 次讀取／秒 |
  | GUI 開著 | 6.9–8.6% | 4.5–5.6% |

  剩下的主執行緒負載主要是每秒一次的自動重啟檢查（讀取每台的登記，16 台約 9 ms）。
  另外以 pipe 用戶端送出半個要求或不送就被強制結束（10 次）、GUI 在啟動後 0.3／0.7／1.5／4／6 秒被結束，
  修正前後都沒有空轉，之後清單照常讀取。

## 視窗開啟大小

- 主視窗預設 1380×860（最小 980×640），主控台視窗預設 1020×820（最小 460×280），單位是套用 Windows 顯示縮放前的邏輯像素。
- 首次開啟時，視窗連同標題列與邊框限制在所在螢幕的可用區域（扣掉工作列）內，並在可用區域中置中。可用區域足夠時維持預設大小。
- 可用區域小於最小尺寸時，最小尺寸一併縮小到可用區域，版面依既有斷點顯示並可捲動。
- 計算在 `src-tauri/src/window_placement.rs` 的 `fit_to_work_area`，單元測試涵蓋 1366×768@100%、1920×1080@125%、可用區域小於最小尺寸與副螢幕座標。
  `Monitor::work_area()` 是實體像素，先扣掉框線再除以縮放比例換算成邏輯像素。
- 不記住上次的視窗大小與位置。

## GUI 冷啟動計時

GUI 不常駐：每次從系統匣或捷徑開啟都是冷啟動（新程序、新的 WebView2）。每次啟動在 GUI 診斷紀錄
（`<應用程式資料夾>\logs\gui-*.jsonl`，開發版為 `InstanceHarbor Dev\logs\<工作區名稱>\gui-*.jsonl`）寫入一筆 `gui-startup` 事件。數值是從 Windows 建立程序起算的毫秒，
包含 `main` 之前的載入時間。

| 標記 | 位置 | 意義 |
|---|---|---|
| `main` … `diagnostics-open` | `native` | `main` 開始、安裝租約、WebView2 檢查、工作區、單一實例鎖、診斷紀錄開啟 |
| `setup`、`window-theme`、`window-built`、`setup-done` | `native` | Tauri setup 開始、決定建立視窗時的主題與背景色（見「開啟視窗時的主題與背景色」）、`WebviewWindowBuilder::build` 回傳（含建立 WebView2）、系統匣建立完成 |
| `present-window`、`window-shown` | `native` | 頁面第一次呼叫 `present_window`、視窗實際顯示 |
| `page-navigation-start` | `page` | WebView2 開始載入頁面 |
| `page-script-start`、`page-mounted` | `page` | 主程式包執行完畢、Vue 掛載完成 |
| `page-preferences-read`、`page-window-presented` | `page` | 收到外觀設定、`present_window` 回傳 |
| `page-first-list-read`、`page-first-list-rendered`、`page-first-list-painted` | `page` | 收到第一份實例清單、DOM 更新、第一次繪製 |

量測方式：建置開發版（`./packaging/build-product.ps1 -Development`，`dev-channel` 繼承 release 最佳化），再執行

```powershell
./tests/measure-gui-cold-start.ps1 -Workspace (Join-Path $env:LOCALAPPDATA 'InstanceHarbor Dev/workspaces/agent-cold-start') -Runs 10
```

腳本先連線該工作區的 Manager（模擬 Manager 常駐、點系統匣開 GUI），逐次啟動 GUI、讀出 `gui-startup`，
再以 PID 結束自己啟動的 GUI，最後請該工作區的 Manager 結束。同一工作區的開發版 GUI 開著時，腳本會等待，不會關閉它；其他工作區的 GUI 不影響量測。
`-BinaryDirectory` 可指定另一份建置，`-BrowserArguments` 可在不重建的情況下比較 WebView2 參數。

冷啟動的時間大多花在建立 WebView2（`setup` 到 `window-built` 約 580 ms），這段由 WebView2 自己決定。
為了不讓頁面載入後再等讀取，GUI 綁定工作區後立刻在背景執行緒讀外觀設定（`preferences-snapshot`）與實例清單
（`instance-snapshot`），和建立 WebView2 同時進行（`src-tauri/src/startup_prefetch.rs`）。讀取走與頁面呼叫相同、
會寫診斷紀錄的路徑；頁面第一次以背景方式呼叫同一動作時直接拿到結果，不再寫一次紀錄。結果在完成後超過 1.5 秒
（清單輪詢間隔）才被取用時捨棄，頁面改為重新讀取，所以畫面上的清單不會比一次輪詢更舊。

2026-11 在開發機量測（中位數，各 10 次以上）：第一份清單畫出從約 1006 ms 降到約 880 ms，視窗顯示從約 1009 ms
降到約 950 ms。試過但沒有超出雜訊的做法，因此未採用：設定頁與操作紀錄頁延遲載入（主程式包 274 kB → 157 kB，
掛載時間沒有可量測的差異）、把診斷紀錄寫入移到 blocking 執行緒池、WebView2 參數
`--no-proxy-server --disable-background-networking --disable-component-update`。

### 開啟視窗時的主題與背景色

主視窗建立時隱藏，頁面套用主題後才由 `present_window` 顯示（`src-tauri/src/startup_theme.rs`）。

- **頁面的第一個畫面（#94 第二次修正）**：視窗隱藏時，WebView2 已經把頁面畫過一次；視窗出現時先送出這個舊畫面，
  再畫新的。頁面還沒讀到外觀設定時預設「跟隨系統」，依 `prefers-color-scheme` 決定主題，而 WebView2 的這個值
  在建立時取自視窗主題（未指定時跟隨 Windows）。所以深色設定在淺色 Windows 下，第一個畫面是淺色頁面，
  視窗出現後約 7–15 個畫格（120–260 ms）是亮的，之後才變成深色。
- 修正：建立主視窗前直接讀工作區的 `preferences.json` 取得主題（不等 Manager，也不等 `startup_prefetch`），
  以 `WebviewWindowBuilder::theme` 指定視窗主題，頁面第一個畫面就是正確主題。讀不到、設定無效或為「跟隨系統」時，
  依 Windows 的應用程式色彩模式（`AppsUseLightTheme`）決定。之後 `present_window` 依頁面實際的設定改回
  「跟隨系統」或指定主題。
- **WebView2 畫第一個畫面之前**：WebView2 先填入預設背景色，沒設定時是白色。建立主視窗時依同一個主題設定視窗與
  WebView2 的背景色（Tauri `background_color`）：深色 `#121c2b`、淺色 `#f4f6fa`，與 `src/app.css` 的 `--bg`
  相同（單元測試會核對）。`present_window` 顯示視窗前依實際主題再設定一次，之後切換主題時同樣更新。
- 曾試過讓 setup 最多等預讀 50 ms：每次實際等 32–50 ms（setup 開始時預讀通常還沒完成），已改為直接讀檔。

逐畫格檢查：`tests/sample-gui-open-pixels.ps1` 從視窗出現起連續擷取內容區（每次擷取會等桌面合成一次，
實測平均 17–19 ms 一次，60 Hz 螢幕的合成間隔為 16.67 ms，涵蓋約 93% 的合成畫格），持續 1.5 秒，
在 24 × 16 個點判斷亮暗，統計與主題相反的畫格，並把每次的第一個不符畫格存成 BMP。

```powershell
./tests/sample-gui-open-pixels.ps1 -Workspace (Join-Path $env:LOCALAPPDATA 'InstanceHarbor Dev/workspaces/agent-frames') -Theme dark -Launch Reopen -Runs 10
```

- `-Theme` 為 `dark`、`light` 或 `system`（腳本會改寫該工作區的外觀設定；`system` 依 Windows 設定判斷）。
- `-Launch Reopen` 模擬使用者流程：Manager 常駐，先用標題列 ✕（`SC_CLOSE`）關閉 GUI，再對該工作區自己的 Manager
  系統匣視窗送出左鍵點擊訊息重新開啟。`-Launch Cold` 先 `app-exit` 結束該工作區的 GUI 與 Manager，再直接啟動 GUI。
- 腳本在測試視窗還隱藏時，於同一位置放一塊洋紅色背景板，並把測試視窗與背景板設為最上層，結束時移除；
  其他視窗不會透出來。開窗淡入動畫期間會看到洋紅色，只列出、不算失敗。執行期間螢幕中央會被蓋住約 1.5 秒。
- 舊的 `capture-gui-startup-frames.ps1` 每 30–40 ms 才擷取一次，且背景板是主題色，抓不到這次的閃爍，已由本腳本取代。
- 修正前（d68e9b0）與修正後在開發機（Windows 淺色模式、60 Hz）各跑 10 次：

  | 主題 | 開啟方式 | 修正前：出現不符畫格的次數，持續時間 | 修正後 |
  |---|---|---|---|
  | 深色 | 冷啟動 | 10／10，118–201 ms | 0／10 |
  | 深色 | ✕ 後由系統匣重開 | 10／10，150–259 ms | 0／10 |
  | 淺色 | 冷啟動 | 0／10 | 0／10 |
  | 淺色 | ✕ 後由系統匣重開 | 0／10 | 0／10 |

## 應用程式設定的分頁

「應用程式設定」的側欄依分組排列（#151），每組上方顯示組名，窄視窗時每組的分頁排成一列：

| 分組 | 分頁 |
|---|---|
| 一般 | 語言與外觀 |
| 伺服器預設 | Java 與 JVM、初始化預設、測試管理員 |
| 伺服器資料夾與核心 | 伺服器資料夾、伺服器核心 |
| 維護 | 清除快取 |
| 關於 | 關於與更新 |

選中的分頁字體加粗，側欄寬度依最寬的粗體名稱決定（至少 155px），所以選取分頁不會改變名稱的換行。

「伺服器資料夾」上半部是「管理資料夾」（掃描的允許與排除路徑，`scan-policy.json`），下半部是「新伺服器」
（新伺服器的預設位置，`creation-defaults.json`）。兩塊共用頁尾的「還原變更」與「儲存設定」，與其他分頁相同：
「儲存設定」只寫入有修改的那一塊。管理資料夾有修改時，先顯示「確認管理範圍變更」，按「取消」則兩塊都不儲存；
確認後先儲存管理資料夾，再儲存預設位置。預設位置儲存失敗時，頁尾顯示「管理資料夾已儲存，新伺服器的預設位置仍在草稿中」，
預設位置保留草稿，可修正後再按一次。分組與合併只改畫面位置，設定檔格式不變。

## 介面語言

- 「應用程式設定」→「介面語言」的選項依序為「跟隨系統」、English、繁體中文。預設為「跟隨系統」，沒有語言設定的舊偏好設定也視為跟隨系統。
- 跟隨系統時，Windows 顯示語言為繁體中文（台灣、香港、澳門）才使用繁體中文，其他語言一律使用英文。前端 `resolveLanguage` 與後端 `presentation.rs` 的後台視窗標題使用同一規則。
- 介面文字放在 `src/i18n.ts`（共用字串）與 `src/messages/*.ts`（依區域分檔）。每筆為 `[繁體中文, English]`，兩種語言的 `{參數}` 必須相同。
- 元件用 `useAppLanguage()` 的 `t()`；元件外的程式（例如 `manager.ts`）用 `tr()`，同樣跟隨目前語言。
- `src/hardcoded-text.test.mjs` 會在 `.vue`、`.ts` 出現寫死的中文時失敗。資料用途的中文（語言名稱、後端送來的分類 ID）列在測試的允許清單。開發者用的 `console` 訊息使用英文。
- 「初始化預設」與世界設定的欄位資料由後端 `policy_catalog.rs` 提供。後端回傳的中文 `label`、`reason`、`source` 保持不變，另附 `reasonCode`、`sourceKind`、`sourceKey`；前端依欄位 key 與這些代碼翻譯（`src/messages/policy.ts`）。新增欄位或原因時，`policy-catalog.test.mjs` 會要求補上翻譯，且中文必須與後端一致。

## 焦點框與捲動區

- 停用（`disabled`）或暫時唯讀（`readonly`）的輸入欄位一律變淡、顯示禁止游標，並隱藏輸入游標，避免看起來仍可輸入。規則在 `src/app.css`。
- 焦點框的寬度與外擴距離由 `src/app.css` 的 `--focus-ring-width`、`--focus-ring-offset` 定義，合計為 `--focus-ring-extent`。
- 對話框裡的 `OverlayScroll` 捲動區在上緣與左緣保留 `--focus-ring-extent` 的內距，並以相同的負外距抵銷，內容位置與寬度不變；右緣與下緣原本的內距已大於焦點框外擴量。
- 覆寫 `.overlay-viewport` 內距時，每一邊都不得小於 `--focus-ring-extent`，否則靠邊輸入框的焦點框會被裁切。`src/focus-ring.test.mjs` 會檢查這項規則。
- 首次讀取的進度條 `InitialQueryProgress` 有兩種版面。實例清單與操作紀錄這類整頁清單加 `centered`：進度條以絕對定位
  對齊最近的定位祖先，在它前一個元素（例如表格標題列）以下的區域水平與垂直置中。在 `OverlayScroll` 裡，這個祖先是不會捲動的
  外框，所以表格比可見區域寬、出現橫向捲軸時，進度條仍停在可見區域中間。操作紀錄頁讀取時讓卡片填滿可見高度，進度條在卡片中間。
  對話框內維持預設的靠左版面。`src/initial-query-progress.test.mjs` 會檢查這項規則。
- `OverlayScroll` 的捲動區只在內容需要捲動時才能用 Tab 選到，讓鍵盤可以捲動；不需要捲動時，Tab 直接跳到裡面的控制項，不會停在整個容器上。

## 用 DevTools 檢查 GUI 畫面

GUI 是 WebView2 裡的網頁。開發版 GUI 啟動時若帶有 WebView2 的除錯參數，就能用 Chrome DevTools Protocol（CDP）連進去，
讀取 DOM、無障礙樹與 CSS，截圖，或在頁面執行檢查程式。不需要改程式碼，也不需要重新建置。

1. 建置開發版（`./packaging/build-product.ps1 -Development`），並準備隔離的 Agent 工作區。
2. 以環境變數啟動 GUI，除錯 Port 只綁定本機：

   ```powershell
   $bin = 'src-tauri/target/x86_64-pc-windows-msvc/dev-channel'
   $workspace = Join-Path $env:LOCALAPPDATA 'InstanceHarbor Dev/workspaces/agent-devtools'
   & "$bin/ihctl.exe" $workspace init
   $start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path "$bin/InstanceHarborDev.exe").Path)
   $start.UseShellExecute = $false
   $start.Environment['IH_WORKSPACE'] = $workspace
   $start.Environment['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--remote-debugging-address=127.0.0.1 --remote-debugging-port=9222'
   [Diagnostics.Process]::Start($start)
   ```

3. 確認 `http://127.0.0.1:9222/json/version` 有回應，頁面是 `http://tauri.localhost/`。
4. 用任何 CDP 用戶端連線。Agent 可用 [chrome-devtools-mcp](https://github.com/ChromeDevTools/chrome-devtools-mcp)，
   以 `--browser-url=http://127.0.0.1:9222` 連到既有的瀏覽器，不另外啟動 Chrome。常用工具：`take_snapshot`（無障礙樹）、
   `take_screenshot`、`evaluate_script`（例如找出超出容器的元素）、`get_css_styles`、`emulate`（切換深淺色）。
5. 檢查完成後執行 `ihctl <工作區> app-exit`，結束 GUI 與該工作區的 Manager，除錯 Port 隨之關閉。

注意事項：

- 只在開發版與隔離工作區使用。除錯 Port 能控制整個頁面，包括呼叫管理指令；不要綁定 `127.0.0.1` 以外的位址。
- 同一時間只有一個 GUI 能使用 9222。同時檢查多個工作區時，改用不同 Port，並讓用戶端連到對應的位址。
- `tests/measure-gui-cold-start.ps1 -BrowserArguments` 與 `tests/verify-native-file-access.mjs` 也用同一個環境變數傳入 WebView2 參數。

## Windows 檔案存取與部分清單

- `ihctl WORKSPACE list` 保留 JSON 陣列，個別登記無法讀取時會把原因寫到標準錯誤。
  自動化可使用 `list --details`，從同一份 JSON 取得 `rows` 與 `issues`。
- 清單優先向已啟動的 Manager 查詢。沒有可用的 Manager 時，唯讀核對已提交的登記與掃描規則。
  清單不建立或寫入 `manager.lock`。如果兩次檢查間資料仍變動，短暫重讀後回報清單尚未核對。
- 清單有個別異常時，GUI 仍顯示其餘可核對的實例，並列出檔名和原因。
  若無法排除登記衝突，啟動會被拒絕。已核對的運行中實例仍可正常停止。
- 每個 `issues` 項目帶 `stage`：`registration` 是登記檔本身無法讀取，`observation` 是登記可讀、但讀取狀態、
  核對管理範圍或解析實例資料夾失敗。`observation` 另帶 `name`、`code`（錯誤開頭的穩定代碼，例如
  `PathRedirected`、`FileAccess`、`OsError`、`InvalidStateFile`）與 `osError`，原因 `reason` 可能是
  `FileInUse`、`AccessDenied`、`PathRedirected`、`InvalidStateFile` 或 `ObservationUnconfirmed`。原始錯誤可能含使用者路徑，
  所以只保留代碼、結尾的 OS 錯誤碼與 `FileAccess` 的階段和檔案類別。
- 狀態無法讀取的實例仍留在 `rows`，`state` 為 `StateUnconfirmed`，`stateIssue` 帶同樣的原因。GUI 在清單列與詳細資料
  顯示原因，這台實例在狀態核對前不能啟動、停止或移除；系統匣「結束」把它算成不是已停止。只有實例資料夾無法解析時，
  列保留讀到的狀態，只少了路徑資料，橫幅仍列出原因。
- 橫幅的「複製診斷資料」複製上述欄位的 JSON（`registry-issues.ts` 的 `registryDiagnosticText`），不含路徑。
- 「核心維護」的「更新核心」停用時，對話框在按鈕上方直接顯示 `core-state` 的 `reason`（`core-diagnostics.ts` 的
  `coreBlockedMessage`），不只放在滑鼠提示。
- 外觀設定、全域 Java 與掃描範圍的短暫共用違規會有限重試。
  無法讀取外觀設定時，GUI 保留最後讀到的設定，若沒有讀取紀錄則顯示尚未讀取。
  無法讀取或核對原檔時，設定儲存會保留原檔。
  外觀草稿若與磁碟上的版本衝突，重試讀取後可核對草稿，再明確儲存。
- `preferences-snapshot` 回傳 `preferences` 和 `revision`，供編輯器呼叫
  `save-preferences JSON REVISION` 時拒絕舊草稿。已存在的單參數 CLI 呼叫仍相容。
- 可用 `tests/verify-file-access.ps1` 在全新隔離目錄驗證 CLI，接著執行
  `tests/verify-native-file-access.mjs` 驗證原生 GUI。測試使用合成登記，無須啟動 Java 或 Minecraft。

## 代理與插件唯讀診斷

選取已登記的後端實例，展開「工作階段與診斷資料」後手動核對。可指定已登記的 Velocity、路由別名，
以及後端 `plugins/` 內的 JAR 檔名。留空時，診斷會嘗試找出唯一符合已登記端點的路由，
並以建服收據上的插件雜湊辨識插件。無法唯一辨識時可手動指定。

```powershell
$options = @{ proxy = 'diagnostics-velocity'; route = 'paper'; plugin = 'LuckPerms-Bukkit-5.5.85.jar' } | ConvertTo-Json -Compress
& $ihctl $workspace instance-diagnostics diagnostics-paper $options
```

配置結果取自磁碟上的 `velocity.toml`、後端 `server.properties` 與實例登記。首版只比對明確的 IPv4 與連接埠。
運作結果核對兩端當次 Run ID、程序身分、監聽程序和就緒證據。只有當次日誌配對、仍可核對兩端的本機連線，
而且代理路由配置沒有在啟動後修改時，才顯示已觀察到轉送。插件 JAR 存在、開始啟用、啟用成功、失敗和停用各有狀態，
依當次 Host 日誌判定。格式不明、證據過期或讀取期間變動時，回報未確認。

這項查詢不寫入工作區或應用程式日誌，不送後台指令，也不進行 DNS 或遠端探測。
玩家連線在 GUI 與 CLI 一律顯示未驗證，實際登入證據記錄在隔離驗收結果。

## 新增管理資料夾

在實例頁選擇「新增管理資料夾」，用 Windows 資料夾選取器指定目前工作區的 `instances`
或其子目錄。選取後會自動唯讀掃描，單台和多台使用同一個入口。可登記的伺服器預設勾選；
取消勾選子資料夾會在儲存時加入黑名單。儲存新增的白名單後，程式在原地登記符合條件的伺服器，
並回報逐台結果。登記不會啟動伺服器或修改來源檔案。首次啟動時核對本機 Java；
若無相容版本，保留登記並可從實例設定指定 Java。
管理服務持續核對已儲存的白名單，在後續發現符合條件的伺服器時也會登記。沒有白名單時停止自動探索。

白名單與黑名單的每列都能手動輸入、用資料夾圖示開啟選取器，或用垃圾桶圖示確認移除草稿。
已有路徑的列從該路徑的父資料夾開啟選取器。空白列從程式所在資料夾開始。
編輯時逐列核對資料夾，黑名單每列必須位於某個白名單資料夾底下，且排除優先。
按「儲存」時核對管理範圍的影響並顯示確認。取消確認會保留草稿。
規則無效時保留前一次已儲存的名單。從管理範圍排除運行中的實例後，仍可在原工作階段正常停止。
由管理資料夾登記的實例在停服後才離開清單。以往已登記和透過「建立實例」新增的實例會在白名單調整後保留，
明確加入黑名單時則遵循相同的排除及停服流程。

### 伺服器核心 JAR

核心 JAR 不限檔名。登記時依下列順序找出核心，並記下實際檔名：

1. 有 `server.jar` 時使用它。
2. 否則使用資料夾最上層唯一一個自稱為同類核心的 JAR。代理資料夾只接受 Velocity，伺服器資料夾不接受 Velocity。
3. 伺服器資料夾沒有自稱核心的 JAR、但最上層只有一個 JAR 時（例如 Spigot），使用那一個。

同類核心超過一個時回報 `CoreArtifactAmbiguous`。插件放在 `plugins` 裡，不影響判斷。

鎖定的 Velocity 核心雜湊 `db6be7e3…aaa` 對應官方的 `velocity-4.2.1-SNAPSHOT-38.jar`（build 38，stable）。檔名標示的 build 與此不同時，以雜湊為準。內建清單沒有的官方 build 會改用 PaperMC 官方清單核對。

核心自述的內容在本機讀取，不需要網路，也不會執行核心：

| 核心 | 讀取位置 | 取得的資訊 |
|---|---|---|
| Paperclip 核心（Paper、Folia、Purpur 等 Paper 分支） | `META-INF/patches.list`、`version.json` | 家族、Minecraft 版本、Java 版本 |
| Velocity | `MANIFEST.MF` | 版本 |
| Spigot bundler（新版） | `META-INF/versions.list` | 家族、Minecraft 版本 |
| 舊版 Spigot／CraftBukkit | `META-INF/maven/.../pom.properties` | Minecraft 版本 |

沒有寫明 Java 版本時，讀主類別（`Main-Class`）的 class 檔版本，得到能載入它的最低 Java。

核心分成三級，**都不拒絕**，只有已核對的核心沒有警告：

1. **已核對**：SHA-256 在內建清單，或與 PaperMC 官方清單（`fill.papermc.io`）完全相符。內建清單沒有的 Paper、Folia、Velocity 才會連線查詢；結果記入登記，之後離線也能使用。核心更新與共用核心只接受這一級。
2. **未核對但可讀出版本**：Paper 分支（例如 Purpur）、Spigot、官方清單沒有的雜湊（`CoreNotInCatalog`），或連不上官方清單（`CoreCatalogUnavailable`，一分鐘內不重查）。登記會標記為未核對，Java 依核心自述的 Minecraft 版本自動選擇；預覽與詳細面板顯示警告。
3. **無法辨認**（`CoreUnrecognized`）：讀不出 Minecraft 版本。仍可登記，但啟動前要在實例設定選擇 Java。

Spigot 由 BuildTools 在本機建置，沒有官方檔案可比對，所以內建清單以外的 Spigot 一律是未核對。

實例清單與詳細面板的核心版本（`presentation::core_metadata`）和「核心維護」用相同的來源。
離線辨識（`core_identity`）只讀取 JAR 的 ZIP 目錄與幾個小型中繼資料檔，不啟動 Java：

- Paper 與 Folia：`paper-api` 或 `folia-api` 函式庫的路徑，例如 `dev/folia/folia-api/26.3.build.28-stable/`，可讀出 Minecraft 版本與 build。
  兩者同時出現時無法判斷，視為無法辨識。
- Spigot：BuildTools 產生的 bundler JAR（1.18 起）讀 `META-INF/versions.list`，格式為 `<sha256> *spigot-<版本>-R0.1-SNAPSHOT.jar`；
  較舊的 Spigot（1.8.8～1.17.1，含 1.14 起的 `version.json`）讀 Maven `pom.properties`。只有 Minecraft 版本，沒有 build。
  舊版 JAR 內含整個伺服器，約有 12,000～26,000 個項目，所以核心的 ZIP 目錄上限為 65,535 個項目，大小仍限制在 4 MB。
- 舊版 Paper（1.14、1.14.4）沒有 API 函式庫，只能靠內建清單的雜湊辨識。

清單的判斷與「核心維護」相同：

1. 目前 JAR 的 SHA-256 在內建清單，或與已核對的登記相符（`trusted_profile`）：顯示該版本，為已核對。
2. 否則顯示離線辨識的結果；無法離線辨識時，顯示同雜湊的未核對登記。兩者都標示為離線辨識。
3. 都沒有時顯示「尚未核對」。

清單每隔幾秒刷新，核心檔有 40～90 MB，所以離線辨識成功的核心以「檔案長度與 ZIP 目錄不變」為條件沿用上次的 SHA-256。
ZIP 目錄記錄每個項目的 CRC，任一項目內容改變都會使目錄改變並重新計算。無法離線辨識的核心每次都重新計算。

清單中繼資料以 `offline: true` 標示離線辨識的版本，介面在滑鼠提示與詳細面板說明「版本由核心檔內容讀出，未與內建清單或官方來源比對。」。
離線辨識與網路無關：清單刷新時不連線核對，所以網路正常時也可能出現。
「核心維護」在核心未核對時以 `identified` 回傳離線辨識的版本，「目前版本」只加註「（離線辨識）」；核心更新是否可用仍依 `trusted_profile`，不因離線辨識而改變。

#### 未核對核心的其他功能（#166）

只有核心更新需要已核對的核心（`trusted_profile`）。世界設定、遊戲規則（即時與停止後寫入存檔）、自動選擇 Java、
啟動前的設定差異與主控台標題，改用 `core_maintenance::known_profile`：依序採用內建清單、同雜湊的登記（含未核對的登記），
沒有登記時採用核心 JAR 自己的標示（`core_artifact::claim`）。登記的雜湊與目前 JAR 不符時仍視為核心已變更，不沿用舊資料。
世界設定的回應以 `coreUnverified: true` 標示未核對的核心，設定頁顯示警告，但不擋操作。

世界設定與初始化預設的欄位依「核心種類＋Minecraft 版本」決定（`policy_catalog.rs`）。Paper、Spigot、Folia 從 1.8.8 到 1.21.8，
以及 26.1 起的任何正式版都能解析，不再限於 `PROFILES` 列出的版本（`PROFILES` 只是初始化預設頁提供的版本選項）。
各欄位從哪個版本開始存在，依 Spigot 1.8.8～26.3 伺服器 JAR 中實際出現的設定鍵決定；位於「最後一個確認沒有」與「第一個確認有」
之間的版本，欄位標示為未核對（`versionUnverified`），不猜測。1.21.9～1.21.11 改了遊戲規則名稱但仍存於 `level.dat`，
尚未核對，所以暫不解析。快照與預發行版（例如 `26.3-pre1`）也不解析。

#### 共用核心

相同 SHA-256 的核心只存一份（#62）。新建立的實例與做過核心更新（含還原）的實例使用共用核心；既有實例不主動轉換。

- **共用區**：工作區的 `shared-cores/<SHA-256>.jar`，設為唯讀。不跨工作區共用。
- **實例資料夾**：核心 JAR 是共用區檔案的另一個檔名（NTFS hardlink），所以資料夾仍可單獨啟動，移除管理與匯出不受影響。
  hardlink 共用唯讀屬性，所以實例資料夾裡的核心也是唯讀；要手動換核心時，請用核心維護。
- **不同磁碟或連結失敗**：實例不在工作區所在的磁碟時直接複製，不放進共用區；建立連結失敗時，也改為一般（可寫入）複製。
- **所有核心種類**都適用。共用依據是內容的 SHA-256 完全相同，不要求已向官方來源核對。
- **更新**：新核心先放進共用區，再以連結替換實例的核心檔名。舊檔名是唯讀的，替換使用 `FileRenameInfoEx` 加上忽略唯讀，其他實例的檔名不受影響。
  與 #112 一起運作：官方檔名改名時，新名稱同樣是共用檔的連結，舊名稱只是被刪除。備份 `before.jar` 仍是獨立的複本。
- **啟動**：Host 以「允許讀取與刪除檔名、不允許寫入」開啟核心，直到 Java 結束。所以 A、B 共用同一份、B 執行中時，已停止的 A 仍可更新（只改 A 的檔名），而執行中的核心任何人都無法改寫。
  核心是共用檔（檔名超過一個）時，啟動前核對 SHA-256 與登記相同，不符就拒絕啟動（`SharedCoreDigestMismatch`）。
- **使用中的判斷**：Windows Restart Manager 會把「透過另一個檔名開著同一份檔案」的程序也算進去。刪除伺服器資料與匯入檢查核心是否使用中時，共用檔（檔名超過一個）不計入其他已登記實例目前仍存活的 Host 與 Java；這個資料夾自己的執行與其他程序仍會擋下（`CoreInUse`）。
- **畫面**：詳細面板顯示「共用核心：N 台使用同一份」。N 只計算伺服器清單中的伺服器：已登記、未移除管理、在管理範圍內，而且核心檔就是這份共用檔（#156）。共用檔的其他檔名另外說明，不計入 N：在 `agent-rebuild-archives/` 底下的顯示「另有 M 份在重建封存中」（`replace` 重建時整個舊資料夾連同核心移入封存）；其餘的顯示「另有 M 份在伺服器清單以外的資料夾」，例如移除管理後保留的資料夾。`history/` 只放執行紀錄，不含核心檔。檔名以 `FindFirstFileNameW` 列出，只讀取，不改動共用檔或封存。工作區位於資料夾掛載點（非磁碟機代號），或系統不允許列出檔名時（例如由 MSIX 套件化程式啟動、受檔案系統虛擬化影響的程序會得到 os error 50），總數照常計算，封存中的檔名改算在「伺服器清單以外的資料夾」。
- **清理**：「清除快取」列出沒有伺服器清單中的伺服器使用的共用檔，定義與詳細面板相同。只剩共用區自己那一個檔名、而且沒有程序開啟時可以刪除。還有重建封存或其他資料夾的檔名時列為「保留」，說明各有幾份、刪除這些檔案前無法釋放空間，不會刪除。有登記讀不到時，有其他檔名的共用檔一律不列出。
- 舊的隱藏實驗 `shared-core.enabled`（啟動時另外複製到 `shared-core/`）已移除；既有工作區留下的 `shared-core` 資料夾不再使用，可以手動刪除。

#### Spigot 更新檢查（只檢查）

Spigot 沒有官方下載，要用 BuildTools 在本機建置，所以 InstanceHarbor 只檢查是否有新建置，不下載也不更新。
「更新核心」與批次更新對 Spigot 一律停用，「核心維護」改顯示 BuildTools 官方說明連結。
檢查沿用其他核心的時機（清單載入時與按「檢查更新」），結果只存在前端的核心檢查快取，沒有另外的排程。

- **來源**：BuildTools 讀的公開目錄 `https://hub.spigotmc.org/versions/`，每個 Minecraft 版本一個 `<版本>.json`，另有 `latest.json`。
  檔案的 `name` 是 Jenkins 建置編號（舊版本可能帶字尾，例如 `1573k`），`refs.Spigot` 與 `refs.CraftBukkit` 是完整 commit。
  一次檢查每個 Minecraft 版本讀一個版本檔，`latest.json` 只讀一次。User-Agent 是 `InstanceHarbor/2.0`。
- **JAR 內的版本**（`core_source/spigot_revision.rs`）：讀 `Implementation-Version`，取 Spigot 與 CraftBukkit commit 的前 7 碼。
  - 舊格式在外層 `META-INF/MANIFEST.MF`：`git-Spigot-<Spigot>-<CraftBukkit>`；1.17 起前面是建置編號，例如 `3284a-Spigot-…`。
  - 1.18 起的 bundler JAR 外層沒有這個欄位，版本在 `META-INF/versions.list` 指向的內層 `META-INF/versions/spigot-*.jar` 的 MANIFEST，
    例如 `4664-Spigot-bed90fc-e89124d`。內層 JAR 約 20 MB，程式只解壓開頭幾個項目（上限 8 個，每個 64 KiB），並核對 CRC 與大小。
- **比對**：兩個 commit 都與版本檔 `refs` 的前 7 碼相同 →「已是最新」（`Current`）；不同 →「有新建置」（`BuildAvailable`），
  JAR 有建置編號時顯示「目前 N、最新 M」。內建清單以外的 Spigot 也會檢查：Minecraft 版本取自離線辨識，結果不會變成可安裝的候選核心。
- **新的 Minecraft 版本**：`latest.json` 與這個版本檔的 `refs` 相同時，提示此版本就是 Spigot 最新版本；不同時提示已有更新的
  Minecraft 版本與其 Jenkins 建置編號（`latest.json` 沒有寫版本名稱）。這只是提示，主要狀態只看同一個 Minecraft 版本線。
- **無法比對或失敗**只顯示原因，不猜測：`CoreSourceSpigotRevisionUnreadable`（JAR 讀不出 commit）、`CoreSourceSpigotVersionMissing`（HTTP 404）、
  `CoreSourceInvalidSpigotRefs`（版本檔格式不符）、`CoreSourceRefused`（HTTP 401、403、429）、`CoreSourceTimeout`、
  `CoreSourceTransportError`（沒有網路）、`CoreSourceHttpError`、`CoreSourceInvalidJson`。不重試，也不影響其他操作。
- 舊版曾用 SpigotMC Stash 的 commit 計數檢查 1.8.8（「原生版本落後 N 個提交」）。Stash 現在對自動化用戶端回傳 Cloudflare 挑戰頁，
  所以這項檢查已移除。

都無法辨識時顯示「尚未核對」，不沿用登記中的舊版本。原因以代碼回傳（`CorePathUnverified`、`CoreUnreadable`、`CoreProfileUnverified`），
由前端 `src/core-display.ts` 翻譯，顯示在清單儲存格的滑鼠提示與詳細面板。新增代碼時 `src/core-display.test.mjs` 會要求補上翻譯。

核心名稱與 build 一律經 `src/core-display.ts` 的 `coreFamilyName`、`coreBuildText`、`coreVersionText` 顯示，例如 `Paper 26.2 · Build 134`。
登記資料仍存 `PAPER`、`FOLIA` 等原始寫法，比對不分大小寫；未知的種類照原樣顯示。`src/core-display.test.mjs` 會在畫面直接插入 `.family` 或手寫 `Build` 時失敗。

每次啟動前，登記的檔名不存在時，會依上述規則重新尋找並更新登記，例如 Velocity 換成檔名帶有新 build 的 JAR。新核心的雜湊與登記不同時，同家族的核心會被接受（離線時以未核對方式接受）；遊戲伺服器另外要求 Minecraft 版本相同，避免世界被意外升級。其他情況維持原本的錯誤，例如 `CoreArtifactChanged`。

登記與匯入預覽都會用 Windows Restart Manager 查詢哪些程式開著核心 JAR。其他程式（通常是仍在執行的伺服器）開著時回報 `CoreInUse`，不檢查 Port 也不登記。查詢只讀取，不會要求程式關閉。

自動登記需要伺服器核心 JAR 和同層設定；核心未核對時會顯示警告。非 loopback 監聽位址的 Velocity
需在匯入時另外確認位址，自動登記會略過。掃描略過連結及排除路徑，回報名稱、路徑、連接埠及管理權衝突。
達到掃描上限時，請縮小範圍後重新預覽。建立新實例仍由「建立實例」處理。舊版 CLI 匯入命令
及匯入工作紀錄維持相容，桌面版的日常入口是「新增管理資料夾」。

## 移除管理與刪除伺服器資料

詳細面板與實例的右鍵選單都有「移除管理」。伺服器必須已正常停止。對話框有三個選項：

| 選項 | 伺服器資料夾 | InstanceHarbor 設定 | 之後要再管理 |
| --- | --- | --- | --- |
| 移除管理，保留管理設定 | 保留 | 保留 | 「已移除的實例」→「恢復管理」 |
| 移除管理，清除管理設定 | 保留 | 刪除 | 重新匯入；位在管理資料夾內的伺服器改用「恢復管理」 |
| 刪除伺服器資料 | 移到資源回收筒 | 刪除 | 先從資源回收筒還原資料夾，再依上一列處理 |

管理資料夾掃描到的伺服器，以及資料夾位在任一管理資料夾之下的實例（例如建立時加入上層資料夾的實例），清除管理設定後仍保留「不要再自動登記」的紀錄，所以它會出現在「已移除的實例」，下一輪掃描也不會重新登記。
「恢復管理」使用既有的 `adopt`，需要指定 Java，而且 `server.properties` 的 Port 必須與原本登記的相同。

刪除伺服器資料需要輸入實例名稱確認；名稱旁的複製按鈕可以複製實例名稱。下列情況會拒絕刪除，資料不變：

- 實例不是已停止，或核心正被其他程式使用（`CoreInUse`）。
- 資料夾是工作區、工作區內 `instances` 以外的資料夾、`instances` 本身、包含工作區的上層資料夾、
  磁碟根目錄，或底下一層還有其他伺服器資料夾的管理資料夾根目錄。建立或恢復管理的實例，
  自己的資料夾也會列為管理資料夾；這種資料夾底下沒有其他伺服器時可以刪除。
- 資料夾在網路路徑（UNC）上、路徑或內容含有 reparse point（junction、symbolic link 等），
  或資料夾內還有其他受管理的實例。
- 任一其他實例的登記檔讀不到或資料夾路徑無法解析（`DeleteServerOtherInstanceUnconfirmed`）。
  這時無法確認那台實例的資料夾不在要刪除的資料夾裡，所以不略過它，先處理清單上方列出的登記問題再重試。

移到資源回收筒後，程式也會從管理資料夾清單移除這個資料夾的路徑。清單中留著不存在的路徑時，
之後建立實例或變更管理資料夾都會回報「找不到可使用的上層資料夾」。

移動期間不顯示 Windows 的進度視窗，由 InstanceHarbor 顯示進度文字。資料夾太大而無法放進資源回收筒時，Windows 會先詢問是否永久刪除；選「否」會取消，資料與登記都不變。
資料夾移走後才清除登記；清除失敗時回報 `DeleteServerRecycledButRegistered`，可再從右鍵選單移除管理。
「移除管理」不需要伺服器資料夾存在：資料夾已移到資源回收筒或在檔案總管被刪掉時，派送前的核心維護檢查改為核對登記的路徑確實不存在
（連結也算存在），再照常檢查實例已停止與選項；資料夾還在但無法讀取或被重新導向時仍會拒絕。

CLI 對應：

```powershell
ihctl WORKSPACE delete-server NAME NAME
ihctl WORKSPACE removed-instances
ihctl WORKSPACE open-server-folder NAME
ihctl WORKSPACE adopt NAME REQUEST_ID JAVA_EXE
```

`delete-server` 的第二個參數是確認用的實例名稱，必須與第一個完全相同。

## Java 與 JVM、新伺服器的預設位置

「應用程式設定 → Java 與 JVM」的 Java 預設自動挑選與已核對核心相容的本機版本，也可以儲存指定的 `java.exe`。
模式與手動路徑各自保留。切到自動時，路徑欄仍可查看，切回手動時才能編輯或選擇檔案。
新建實例及管理資料夾自動登記的實例會繼承全域設定。已儲存的單台 Java 路徑優先，
清空可繼承實例的 Java 路徑會恢復繼承。變更於下次啟動生效。

全域手動模式與實例的「從已安裝的 Java 選擇」使用同一個可重新掃描的清單。清單顯示已核對版本、來源與執行檔路徑，
有 JDK release 資訊時也顯示架構與供應商。選取列的版本、供應商及路徑共用選取配色的前景色。
手動重新探索時，按鈕將「探索中」與後方的進度指示一起置中，並保留現有清單。減少動態效果模式使用靜態指示。
全域「Java 搜尋範圍」可分別開關 Windows 常見安裝位置、mise、`JAVA_HOME` 與 `PATH`。
搜尋資料夾最多可新增 16 筆。自訂搜尋從指定目錄依深度往下找 JDK，包括同一根目錄的直接安裝與 mise 安裝。
最多深入六層，每個根目錄走訪最多 32,768 筆目錄項目，單一目錄最多檢查 1,024 筆，且略過連結目錄。每次最多探測 32 個自訂候選，
並依實際執行檔路徑去重。
「Java 與 JVM」的「查看搜尋結果」在兩種模式都可使用。清單以唯讀方式顯示目前搜尋範圍，包含未儲存草稿。
「從已安裝的 Java 選擇」在自動模式可見並停用。切到手動模式即可從目前搜尋範圍挑選版本並填入草稿。
搜尋範圍變更後會在背景預先探索。兩個視窗共用符合目前草稿的結果，快速連續修改時合併為最後一次搜尋。
開啟視窗時若目前範圍還未有結果，清單位置會顯示不定進度長條。「重新探索」可手動更新。
伺服器自動配對依已儲存的搜尋設定。Java 模式、手動路徑與搜尋範圍有變更時，頁尾「儲存設定」可用。
按下後核對必填欄位及搜尋範圍，有錯誤會保留草稿並提示修正。

新版工作區將搜尋範圍儲存在 `java-discovery-scope.json`。首次載入時，舊的
`java-discovery.json` 單一路徑會顯示為第一筆搜尋資料夾，舊檔保留供舊版回退使用。
回退時舊版使用原單一路徑與原預設來源。重新啟用新版後會讀回新版儲存的多路徑設定。
先前驗收版儲存的排除值只供讀取舊格式，新版 Java 搜尋會忽略其內容。

自動模式依已核對的核心類型與 Minecraft 版本，從已安裝的相容 Java 主版本挑選較新的穩定版本。
建立預覽會顯示建議主版本。官方下載建立在找不到相容 Java 時保留草稿，並提示到「應用程式設定 → Java 與 JVM」檢查。一般登記後缺少相容 Java 的實例可在實例設定手選。
啟動前重新核對核心和 Java，每次成功派工會在工作階段記錄使用的執行檔。已儲存的實例手動路徑優先。
Windows 預設 mise 搜尋使用帳戶本身的 Local AppData。隔離日誌的位置可獨立指定。明確設定的 `MISE_DATA_DIR` 仍優先。

**記憶體與 JVM 參數的繼承（#150）**

「應用程式設定 → Java 與 JVM」下方的「記憶體與 JVM 參數」設定全域的最小記憶體、最大記憶體、垃圾回收器與 JVM 旗標。
伺服器啟動時，每個欄位依下列順序決定實際值：

1. 「實例設定 → Java 與 JVM」有填的值。
2. 實例留空時，使用全域值。
3. 全域也留空時，使用內建預設：最小 256 MiB、最大 1024 MiB、由 Java 選擇垃圾回收器、沒有額外旗標。

JVM 旗標是一整組：實例有填任何一行，就整組取代全域旗標，不與全域旗標合併。
實例畫面在每個欄位下方顯示實際值與來源（「使用實例設定」「沿用全域」「內建預設」），
欄位旁的按鈕「沿用全域」清空該欄位；區塊下方的「下次啟動使用」列出合併後的 JVM 參數。
留空的欄位無法明確指定「由 Java 選擇」或「沒有旗標」來蓋過全域值，需要時請改全域值或在實例填入明確的值。

- 全域值變更後，各伺服器在下次啟動時套用；執行中的伺服器不受影響。
- 全域值本身要能與內建預設組成有效設定，例如只設定全域最小記憶體 2048 MiB 會被拒絕，因為內建最大記憶體是 1024 MiB。
- 實例設定的儲存、「核對 Java 與 JVM 參數」與啟動前核對都使用合併後的值。最小記憶體大於最大記憶體時，
  錯誤訊息列出兩個值與各自的來源，例如「最小記憶體 2048 MiB（實例設定）大於最大記憶體 1024 MiB（全域）」；
  Java 無法以這組參數啟動時，訊息列出合併後的參數。
- 啟動時，啟動前核對把合併後的參數寫入 run 資料夾的 `launch-jvm.json`，Host 以同一份參數啟動 Java，
  所以核對與實際命令列一致。
- 設定組的「記憶體與 JVM 參數」留空的欄位，套用後該伺服器的欄位也會清空，改為沿用全域值。
- 既有工作區不轉換資料：原本留空的實例欄位直接沿用全域值；沒有全域值時，行為與 1.3.0 相同。

全域值存在工作區的 `global-jvm.json`（例如 `{"minMib": null, "maxMib": 2048, "gc": "g1", "advanced": ["-XX:MaxGCPauseMillis=100"]}`），
不放進 `global-java.json` 或 `preferences.json`：1.3.0 讀這兩個檔案時拒絕不認識的欄位，新增欄位會讓回退後的 1.3.0 無法讀取設定。
1.3.0 不讀 `global-jvm.json`，回退後伺服器以 1.3.0 的方式啟動（實例留空的欄位使用內建預設），
重新使用新版時讀回原設定。指令列可用下列命令讀寫全域值（`save` 需要讀取時取得的 `revision`）：

```powershell
ihctl WORKSPACE global-jvm-settings
ihctl WORKSPACE save-global-jvm-settings '{"minMib":null,"maxMib":2048,"gc":"g1","advanced":[],"revision":"<revision>"}'
```

`ihctl WORKSPACE java-check NAME DRAFT` 的回應包含 `arguments`，即合併後會放在命令列的 JVM 參數。

建立實例時指定名稱、Port、上層資料夾及核心來源。上層資料夾預設帶入「應用程式設定 → 伺服器資料夾」的「新伺服器的預設位置」，未設定時是工作區的 `instances`，每次建立仍可修改。
預設位置可選的資料夾與管理資料夾相同：工作區 `instances` 或其子目錄，或工作區以外的本機資料夾；工作區的其他資料夾、包含工作區的上層資料夾、磁碟根目錄與 UNC 路徑會被拒絕並保留原設定。按「使用預設位置」後儲存即清除設定。
變更只影響之後的建立，已存在的伺服器不會搬動。設定存在工作區的 `creation-defaults.json`（例如 `{"parent": "D:\\Servers"}`，清除後為 `{}`）。
舊版（1.1.0 以前）不讀這個檔案，回退後照舊使用 `instances`，重新使用新版時讀回原設定。
名稱限 1 至 64 個小寫英文字母、數字、連字號或句點，開頭使用字母或數字，版本可直接寫入名稱，例如 `paper-1.14.4`。
名稱不能以句點結尾（Windows 會自動去掉結尾的句點），句點前的部分也不能是 Windows 保留名稱（例如 `con.1`）。
同一規則適用於匯入與管理資料夾自動登記；request ID、run ID 與工作 ID 仍只使用小寫英數與連字號。
確認畫面會顯示完整目的地。目的地尚未被管理資料夾涵蓋時，「新增管理資料夾」預設加入上層資料夾，
可改成實例資料夾本身、更上層的資料夾，或選「不加入管理資料夾」（實例仍受管理，清單維持不變）；其他路徑會被拒絕。
加入的資料夾內若有其他會被自動登記的伺服器，確認畫面以「自動登記為實例」逐列列出實例名稱、核心、Port 與資料夾路徑（沒有時顯示「無」），掃描方式與「新增管理資料夾」相同；
建立前這份清單有變動時，確認會要求重新預覽。切換「新增管理資料夾」只重算管理資料夾與清單（`gui-create-rescope`），不再向官方來源查最新建置；開啟確認畫面後會在背景預先算好每個選項，同一次確認內切換回已算過的選項不再重新掃描。
切換後的重新預覽失敗時，選項改回畫面上那份預覽的選項，並顯示失敗原因；「建立」送出的永遠是畫面上選取的選項。
1.0.x 留下的中斷建立沒有管理資料夾欄位，續做時依當時的方式只把實例資料夾本身加入管理資料夾。
建立完成時，同一個建立工作會立刻登記這些伺服器，不等常駐 Manager 下次掃描；登記失敗只回報 `registrationError`，實例仍已建立，之後由 Manager 掃描補登記。目的地已被涵蓋時不顯示這個選項，也不新增路徑。
「匯入已有伺服器」不會新增管理資料夾。
本機模式只指定核心 JAR，需要的 Mojang JAR 會在核心旁及已知的工作區快取中以 SHA-256 核對。
資料夾與檔案欄使用各自的 Windows 選取器，預設位置依相鄰欄位決定。

Paper、Folia 與 Purpur 各自列出官方 Minecraft 正式版本。Paper 與 Folia 選版後核對該版本最新的穩定建置；
Purpur 沒有穩定頻道，改用官方 API（`api.purpurmc.org/v2/purpur`）中該版本最新、`result` 為 `SUCCESS` 的建置，
畫面顯示「最新成功建置」。確認畫面固定顯示要取得的 Build。確認後會重新核對該 Build 仍在官方清單，
下載核心與配套 Mojang JAR，驗證後才登記：Paper 與 Folia 核對 SHA-256；Purpur 核對官方 MD5，
與核心更新使用同一份 API 解析與下載核對，下載後算出 SHA-256 並記入登記，之後的核心檢查與共用核心都改用 SHA-256（#144）。
Purpur 的 API 不提供檔案大小，下載時以 HTTP 回應的 `Content-Length` 顯示百分比；回應沒有可信的 `Content-Length` 時顯示不定進度條（#157）。核心依 SHA-256 存在 `staging/download-<SHA-256>`；
Purpur 下載前只知道 MD5，所以資料夾內另存 `purpur.md5`；之後建立同一個 build 時依這份紀錄找到資料夾，核對核心的 SHA-256 與 MD5 後直接使用，不再下載。
這份紀錄只用來找資料夾，核對不符時回報 `CoreDownloadCacheInvalid`。「清除快取」刪除「核心下載暫存」的 `download-<SHA-256>` 時，紀錄隨資料夾一起刪除。
無可用建置時可另選版本。Spigot 沒有官方下載，仍只能用本機 JAR 建立。
這個版本若有已核對的初始化對應，會沿用工作區預設。其他版本使用核心預設，保留 loopback、
指定連接埠、正版驗證及停用 RCON 的基本設定。

開啟 GUI 時會載入 WebView 中最後成功取得的公開版本資料，再查 Paper、Folia 與 Purpur，
每 30 分鐘刷新版本與當前選取的建置。等待時保留同一選擇的快取。當選擇器可見且尚未取得
結果時，慢速請求才顯示不定進度條。版本快取供顯示，建立時仍須與官方來源核對。

Spigot 使用 [官方 BuildTools](https://www.spigotmc.org/wiki/buildtools/) 在應用程式外建置。
本機 JAR 建立入口仍接受已核對的核心雜湊。若自行建置的 JAR 與既有核對清單不同，
可先完成伺服器資料夾與連接埠設定，再由 CLI 選擇明確的 Java 匯入。這條路徑適用於
已確定來源的本機成品，日常的管理資料夾自動登記仍依原有核心核對規則。

## 測試管理員權限

「應用程式設定 → 測試管理員」可設定最多 10 位測試管理員（Minecraft 名稱與 UUID）。設定只存在
工作區的 `test-administrators.json`，不進 repository。輸入 Minecraft 名稱後，應用程式會向 Mojang
查詢線上 UUID 並填入，同時改用 Mojang 回傳的名稱大小寫。UUID 欄位唯讀但不變暗，只顯示名稱查到的
UUID；改成另一個名稱（不分大小寫）時清空並重新查詢，已儲存的 UUID 屬於已儲存的名稱。新建實例使用
`online-mode=true`，所以 Mojang 的 UUID 就是伺服器使用的 UUID。查詢只在名稱符合 3 到 16 個英數字
或底線時送出，逾時 8 秒。在名稱欄按 Enter 或點旁邊的 ↵ 按鈕會立即查詢，離開名稱欄也會查詢；
UUID 已屬於這個名稱時按鈕停用，查詢失敗後可再按一次重試。管理員動詞為 `test-admin-lookup <名稱>`，
找不到、網路失敗與被限流各有不同的錯誤訊息。

「LuckPerms 權限」與「OP」是兩個獨立的開關，可任意組合；兩個都關閉，或清單留空，都表示停用，
新建實例不授權也不安裝 LuckPerms。舊的設定檔只有 `administrators` 與 `group`，載入時視為
LuckPerms 開、授予所有權限、OP 關。

- **LuckPerms 權限**：授權內容可選「所有權限（`*`）」或「自訂權限節點」。自訂節點每行一個，只能使用
  `a-z`、`0-9` 與 `._*-`，開頭的 `-` 表示該節點設為 `false`，每個節點最長 200 字元、最多 50 個，
  選自訂卻沒有節點會被拒絕。群組名稱選填：留空時節點直接寫在使用者上；填寫時節點寫在該群組，
  成員加入 `group.<名稱>`。群組不可為 `default`，避免所有玩家都得到全部權限。
  關閉「LuckPerms 權限」或改選「所有權限」時，節點與群組會保留但不套用；只有按各欄旁的「清除」
  才會清空（欄位有內容時才能按）。節點與群組放在「授權內容」下方的「權限節點與群組」折疊區，
  選「自訂權限節點」、已填群組或節點有錯誤時自動展開。
- **OP**：建立實例時寫入 `ops.json`（`uuid`、`name`、`level` 為 4、`bypassesPlayerLimit` 為 `false`），
  使用同一份管理員清單。關閉時不寫 `ops.json`，由伺服器自行建立空的清單。OP 與 LuckPerms
  無關，只開 OP 時不需要也不會安裝 LuckPerms。Velocity 代理沒有 OP：只開 OP 時，建立 Velocity 的預設是不授權，
  確認畫面說明原因；只有明確選「授權」才會停止建立並回報 `UnsupportedTestPermissionPlatform`。

LuckPerms 使用 `config/test-admin-permissions.json` 固定的版本、官方來源與 SHA-256：

| 平台 | 檔案 | 適用核心 |
|---|---|---|
| Bukkit | `LuckPerms-Bukkit-5.5.85.jar` | Paper、Folia、Spigot 等需要 Java 11 以上的版本 |
| Bukkit（Java 8） | `LuckPerms-Bukkit-5.4.145.jar` | 仍以 Java 8 執行的版本，例如 Spigot 1.8.8、Paper 1.14.4 |
| Velocity | `LuckPerms-Velocity-5.5.85.jar` | Velocity 代理 |

5.5 系列以 Java 11 編譯，所以依核心可用的 Java 主版本選擇。設定頁的「下載 LuckPerms」只下載缺少或
雜湊不符的檔案，核對 SHA-256 後才放入工作區的 `plugin-cache/luckperms/`。建立實例時只讀這份快取，
不會下載；快取缺少或雜湊不符時停止建立並說明原因，不改用其他版本。

建立實例的「測試管理員權限」預設依位置決定：`instances/Agent/` 底下的 Agent 隔離實例不授權，
其他位置授權；但開啟的方式都不適用這個核心時（例如 Velocity 只開 OP），預設改為不授權，預覽回傳的
`testAdministrators.skipped` 帶原因代碼（`ProxyHasNoOp` 或 `UnsupportedCore`）。LuckPerms 尚未下載不算不適用，仍會停止建立。可在建立時改為「授權」或「不授權」，兩個開關都適用；確認畫面列出將套用的內容，
例如「授權 1 位 · LuckPerms · OP」。LuckPerms 開啟時，新實例的 `plugins/` 會有核對過的
LuckPerms JAR，`plugins/LuckPerms/`（Velocity 為 `plugins/luckperms/`）寫入 `storage-method: json` 的
`config.yml`、每位管理員的 `json-storage/users/<uuid>.json`，以及讓 `lp user <名稱>` 在首次登入前
就能查到的 `json-storage/uuidcache.txt`。每台實例的權限資料各自獨立。確認畫面會列出授權人數與檔案。
LuckPerms 首次啟動時會向自己的來源下載執行所需的程式庫，需要網路連線。

既有實例不會自動授權，已有 LuckPerms 資料的資料夾也不會被覆寫。需要時先停止並備份該實例，
啟動後在主控台執行 `lp user <名稱> permission set * true`，再用 `lp user <名稱> permission info` 讀回確認。
只放入 JAR 不算授權完成。



## 候選邊界

### Windows 未整合項目

目前開發檢查點的初始化預設與既有世界設定，請見
Windows 初始化與世界設定。
下載請求預設使用 [InstanceHarbor](https://github.com/Command1264/InstanceHarbor) 作為 PaperMC 聯絡網址。
已驗證的下載檔案可在同一工作區重新使用。官方下載建立仍會向官方核對當次確認的建置。
可寫欄位包含已確認的 `server.properties`、新版地獄維度設定，以及已核對版本的 Spigot 數值型 YAML。
新建時已選取的遊戲規則和初始時間在第一個可核對的就緒工作階段套用一次。結果未確認時保留原工作記錄，後續啟動不重送。
既有世界的設定檔與遊戲規則可逐列編輯，由右下角「儲存」提交。規則在下一次已核對的啟動套用，
Manager 在正常停止後自動比對存檔。非預期退出時保留尚未核對的規則目標。
調整目前世界時間是獨立操作，確認後由 Host 送往同一個就緒工作階段並立即讀回。它不加入下次啟動佇列。
世界時間仍在流動時，以即時讀回為準。
執行期間提交的檔案與實例設定會記錄在工作區，待原程序退出、資料目錄與連接埠核對完成後寫入。
Manager 重開可接續待寫入的設定，新啟動在啟動 Java 前完成相同核對。偵測到檔案衝突時保留變更供重審。

Java 與 JVM 頁面顯示有效預設值。欄位可還原上次儲存值，有可核對的預設則也可恢復預設。兩個動作只更新草稿。進階旗標預設摺疊，已有旗標或驗證出錯時會展開。可用有時限的 Java 探測核對草稿，例如 `-XX:ActiveProcessorCount=2`，再手動儲存。
外觀可預覽 Windows 強調色或自選色票。清單選取底色預設不透明度為 25%，可用滑桿或直接輸入 0 到 100 的整數。輸入無效時保留上次有效預覽並停止滑桿同步。觀察狀態盡可能使用原色，必要時使用獨立底色維持對比。較濃的底色優先使用可讀的白字。取消會回復上次設定。

**新增觀察狀態時的顏色檢查**：清單能顯示的每個狀態都列在 `src/instance-state.ts` 的 `stateTones`，並指定一種狀態色（`ok`、`warn`、`error`、`muted`）。選取列的徽章顏色由 `src/theme.ts` 的 `refreshSelectionTheme()` 依選取顏色與不透明度計算，確保對比至少 4.5:1。新增狀態時：

1. 在 `stateTones` 加上狀態與狀態色。
2. 在 `src/app.css` 加上未選取的 `.badge.<狀態>` 規則（`var(--<狀態色>)`），以及選取列 `.instances tr.selected .badge` 的規則（`var(--row-selection-<狀態色>)`）。
3. 執行 `node --test src/instance-state.test.mjs`。介面有名稱卻沒有狀態色，或缺少任一條 CSS 規則時，測試會失敗。
進階自動重啟可設定每次重試間隔、計算視窗和穩定期，Manager 重開後保留排程及暫停狀態。
手動停止會抑制重啟，包含在 InstanceHarbor 後台輸入的 `stop`、`end`、`shutdown`、`restart`（可加 `/` 或 `minecraft:` 等前綴）及 Ctrl+C。
其他就緒後的正常退出（退出碼 0）與一般模式相同，依「非預期退出時重啟」設定處理。
Paper、Folia 從自己的後台收到 stop 時，輸出會有一行 `]: Stopping the server`（RCON 與玩家則是 `[Rcon: …]`、`[玩家名稱: …]`）；Host 依此判定手動停止，所以用方向鍵叫出歷史指令或 Tab 補全的 `stop` 也不會重啟，RCON、插件造成的正常退出則照常重啟。
Velocity 沒有這行輸出：在後台做過 Host 無法讀回的編輯後按 Enter，若 120 秒內正常退出，視為可能的手動停止，不重啟（原因 `ConsoleStopNotVerified`）。
獨立主控台視窗（tier 3）的退出碼 0、130、143 與 `0xC000013A` 無法區分是否為使用者關窗，不重啟；其他退出碼依當機設定處理。

核心維護支援同核心與同版本線的單台替換、備份還原及中斷核對。
Velocity 可在同一個 Velocity 版本內換 build（例如 4.2.1-SNAPSHOT build 38 → 43），Port 以 `velocity.toml` 的 `bind` 核對。
`-SNAPSHOT` 版本只有 BETA 頻道，所以 Velocity 也接受 BETA build；ALPHA 一律不提供，Paper、Folia 仍只接受 STABLE。

核心檔名（#112）：InstanceHarbor 建立的實例一律是 `server.jar`，不改名。原檔名**完全符合**官方下載檔名（`paper-<版本>-<build>.jar`、`folia-…`、`velocity-…`、`purpur-…`；家族小寫、版本以數字開頭、build 為數字）時，同版本換 build 與跨版本更新都改為新版的官方檔名，例如 `velocity-4.2.1-SNAPSHOT-38.jar` → `velocity-4.3.1-SNAPSHOT-52.jar`；`server.jar` 與其他自訂名稱不改。
- 確認畫面（單台更新、跨版本摘要、批次預覽）寫出「檔名會改為 …」，資料來自 `core-check` 與 `core-velocity-target` 的 `renameTo`。
- 新名稱已被其他檔案占用時，更新在任何變更前停止（`CoreFileNameTaken`）。
- 替換時先以新檔名發布新核心，再刪除仍是更新前內容的舊檔；登記的 `core_file` 與核心身分在同一次寫入更新。中途失敗時兩個檔案都在、更新維持待核對；核對（`core-reconcile`）以新檔名判定已套用，再刪除舊檔。
- 每個請求在 `pending.json` 與結果記錄更新前後的檔名（`beforeFile`、`afterFile`）。還原時檔名回到備份當時的名稱，`core-state` 的備份以 `renameTo` 標示；#112 之前的備份沒有記錄檔名，還原時沿用目前的檔名。
已核對的 Velocity 也可以換到較新的 Velocity 版本（例如 4.2.1-SNAPSHOT → 4.3.1），入口是核心維護的「更換 Velocity 版本」，分兩步確認：

1. 選擇目標版本（`core-velocity-versions`）。版本清單取自 fill API 的 `projects/velocity`，依 API 回傳順序判斷新舊，只列出比目前新的版本；SNAPSHOT 照常列出並標示。
2. 摘要頁（`core-velocity-target`）列出「目前版本 → 目標版本」、目標版本最新可用的 build 與發布頻道，以及風險：插件可能需要更新、不備份 `plugins` 與插件資料、會備份 `velocity.toml` 與 `forwarding.secret`。
   勾選「我了解跨版本更新的風險」後才能確認，確認後執行 `core-install-version`。

跨版本更新沿用同版本更新的停止條件與交易，另外把 `velocity.toml` 與 `forwarding.secret` 備份在該請求的 `proxy-files`。
還原跨版本的備份時，先保留目前的這兩個檔案，再放回備份當時的檔案並替換核心；替換沒有完成時，核對會放回目前的檔案。
批次更新只處理同版本的候選，不會包含跨版本更新。
Purpur 以官方 API（`api.purpurmc.org/v2/purpur/<版本>?detailed=true`）檢查同一個 Minecraft 版本線的新 build，只接受 `result` 為 `SUCCESS` 的 build。
API 只提供 MD5，所以目前 JAR 的 build 以 MD5 比對官方清單找出；找不到相符的 build 時不提供更新（`CoreSourceUnverifiedLocalHash`）。
候選以官方 MD5 指定，下載走 HTTPS，內容須與該 MD5 相符；之後計算 SHA-256 登記為已核對，往後的核對都用 SHA-256。
畫面以「核對方式：以 Purpur 官方 MD5 核對」和 SHA-256 核對區分。未核對、只由 JAR 自述為 Purpur 的實例也能更新，更新後改為已核對。
Purpur 的候選在下載前沒有 SHA-256，所以預先下載與批次更新以官方 MD5 指定候選（#113）：
第一次從官方 HTTPS 下載後比對 MD5，相符才計算 SHA-256，並記錄在候選旁的 `<MD5>.sha256`；同一份候選（同批次的其他實例、預先下載後的更新）
一律以這個 SHA-256 核對已存的檔案，不再重新下載。MD5 不符的下載不保留，該台不更新，其他台照常完成（原因 `CoreArtifactDigestMismatch`）。
批次清單的 Purpur 項目標示「以官方 MD5 核對」；批次目標以 `candidateMd5` 取代 `candidateSha256`，其他核心的目標格式與請求 ID 不變。
API 不提供檔案大小，下載時只顯示已下載的大小。

替換核心時，目的地 JAR 只要有任何開啟的檔案代碼（例如清單正在計算無法離線辨識的核心雜湊，或防毒軟體掃描）就會失敗。替換最多等待 5 秒讓這類讀取結束，仍失敗才回報錯誤。
來源檢查依核心及版本分組。開發或部署時可用程序環境
`INSTANCEHARBOR_PAPERMC_CONTACT_URL` 指定另一個有效的 HTTPS 聯絡網址。
Spigot 1.8.8 的原生提交距離和同版本發布資訊各自核對。原生版本顯示落後只提供診斷資訊，Spigot 更新仍需使用已核對的本機 JAR。
在「應用程式設定 → 伺服器核心」可開啟「預先下載 Minecraft 伺服器核心更新」，預設關閉；這只下載伺服器核心 JAR，不會更新 InstanceHarbor 本身。開啟後，常駐 Manager
會核對同版本線的 Paper、Velocity 與 Purpur 更新，並在工作區依 SHA-256（Purpur 下載前依官方 MD5）共用候選。準備期間各實例可繼續運行。
確認更新且符合原有的停止條件後，管理端核對本機候選，再為各台分別備份及替換。
最後一台已更新或移除管理，且目前無安裝使用該檔案時，Manager 會回收候選。關閉設定會停止背景下載，
並回收已無安裝使用的預先下載副本。已準備的候選及待更新實例可在 Manager 重開後重新核對。
共用候選位於本工作區的 `staging/core-prefetch`，和共用核心快取分開。
批次更新可從全部操作或目前多選的實例開啟。確認前可檢查逐台計畫。常駐 Manager 保存批次 ID 及逐台派工狀態。
在進度視窗或操作紀錄選擇「取消剩餘」，仍在排隊或準備候選 JAR 的項目會取消。
已進入核心替換交易的項目會完成或保留結果供核對。已更新項目的備份可從單台核心維護還原。
Manager 重開時先核對已進入替換交易的原請求，已取消的項目保持取消。其餘未進入交易的項目依原計畫重新核對登記與核心身分。

單台核心維護與批次更新都標示目前的階段：核對更新來源、下載核心、使用已下載的核心、核對 SHA-256、備份目前的核心、替換核心。
下載時，來源提供檔案大小（PaperMC fill API 的 `size`）就顯示有數值的進度條與「已下載 / 總大小」，例如 `23.4 / 52.7 MB`（1 MB 為 1024² 位元組）。
來源沒有提供大小時（例如 Purpur），改用 HTTP 回應的 `Content-Length`（#157）：curl 以 `--dump-header -` 把回應標頭寫到 stdout，
只採用最後一個完整 `200` 標頭區塊中唯一、介於 1 位元組與下載上限之間的值。這個值只用於顯示進度，不取代 SHA-256／MD5 核對與 `--max-filesize` 上限，
與實際長度不同也不會讓下載失敗。兩者都沒有時退回無限進度條，只顯示已下載的大小，不推算百分比。
背景預先下載沒有進度畫面，不受影響。

- **單台**：GUI 以 `core_maintenance_with_progress` 指令執行 `core-install-latest`、`core-install` 與 `core-restore`，階段經 Tauri Channel 即時回報。
- **批次**：由常駐 Manager 執行。目前項目的階段寫入 `core-batches/<批次 ID>.progress`，`core-batch-list` 讀出後附在執行中項目的 `progress` 欄位。
  這個檔案只供顯示，遺失或過期都不影響批次結果；同一階段的位元組最多每 0.4 秒寫一次。
- **同一核心只下載一次**：批次中相同 SHA-256（Purpur 為相同官方 MD5）的候選共用一份。開啟預先下載時，Paper、Velocity 與 Purpur 使用 `staging/core-prefetch`；其他情況放在
  `staging/core-batch-candidates`。第二台起顯示「使用已下載的核心」，不顯示下載進度。沒有任何進行中的批次項目需要時，Manager 回收該候選；Purpur 的 `<MD5>.sha256` 紀錄與它指向的檔案一起回收。
操作紀錄預設隱藏 90 天前已結案資料，
保留原始紀錄及結果未確認的工作。

### 從 PowerShell 建立伺服器

Agent 與腳本用兩個指令建立伺服器，流程、檢查與工作紀錄都和 GUI 的「建立實例」相同（#144）：

1. `ihctl.exe <workspace> create-preview <draft-json>`：預覽，不寫入任何資料。回覆就是 GUI 確認畫面的內容
   （`target` 完整目的地、`core`、`javaMajor`、管理資料夾選項與會一起登記的伺服器），另加 `preparation`（測試準備，見下節）、
   `replace`（是否重建）與 `confirmation`。
2. `ihctl.exe <workspace> create-confirm <request-id> <confirmation-json>`：把預覽回覆的 `confirmation` 原樣傳回，
   下載核心（官方來源時）並建立。`request-id` 只用小寫英數與連字號。

草稿（`draft-json`）欄位：

| 欄位 | 必填 | 說明 |
| --- | --- | --- |
| `name` | 是 | 實例名稱，也是資料夾名稱，規則與 GUI 相同 |
| `port` | 是 | 伺服器連接埠，須未被其他實例登記且目前空閒；使用 `profile` 時可省略 |
| `parent` | 否 | 已存在的上層資料夾（不存在時回報 `ScanDirectoryUnavailable`）；省略時用「新伺服器的預設位置」，未設定時是工作區的 `instances` |
| `source` | 是 | `{"kind":"official","family":"PAPER"｜"FOLIA"｜"PURPUR","minecraft":"26.3"}`，或 `{"kind":"local","path":"<核心 JAR>"}`；使用 `profile` 時可省略 |
| `testAdministrators` | 否 | `true` 或 `false`；省略時依 GUI 的預設（`instances/Agent` 底下不授權） |
| `managementFolder` | 否 | `{"kind":"parent"}`（預設）、`{"kind":"none"}` 或 `{"kind":"folder","path":"<目的地或其上層>"}` |
| `permissionJar` | 否 | 測試權限插件：已釘選雜湊的 LuckPerms Bukkit JAR 完整路徑（只支援 Spigot、Paper、Folia） |
| `pluginJar`、`pluginSha256` | 否 | 專案插件 JAR 的完整路徑與 SHA-256，兩個欄位一起填；安裝為 `plugins/project-plugin.jar` |
| `worldType` | 否 | `Flat` 或 `Normal`；省略時沿用初始化設定的世界類型 |
| `profile` | 否 | Agent 設定組，見「Agent 建服設定組」 |
| `replace` | 否 | `true` 時重建同名的 Agent 測服，見「重建 Agent 測服」 |

- 官方來源省略 `build` 時，預覽填入該版本最新的穩定建置（Purpur 為最新成功建置）與它的 SHA-256（Purpur 為官方 MD5）。
  也可以自己帶入 `build` 與 `sha256`（Paper、Folia）或 `md5`（Purpur），不是最新建置時回報 `CreationPreviewChanged`。
- Spigot 沒有官方下載，用 `{"kind":"local"}` 指定已核對的 BuildTools 產物；需要的 Mojang JAR 在核心旁（`mojang.jar` 或
  `mojang_<版本>.jar`）及工作區快取中以 SHA-256 尋找。本機核心只接受內建核對清單中的雜湊。
- 新伺服器使用「應用程式設定」的全域 Java，依核心版本自動選擇；官方來源在確認時找不到相符的 Java 會回報 `AutoJavaUnavailable`。
- 確認時重新檢查整份預覽。工作區、連接埠、官方建置或要重建的登記在預覽後有變動時回報 `CreationPreviewChanged`，重新預覽即可。
- 用同一個 `request-id` 與相同的 `confirmation` 重送會讀回第一次的結果（`replayed: true`），內容不同則回報 `RequestConflict`。
  建立中斷時，用同一個指令重送就會續做。GUI 與 CLI 寫入同一種工作紀錄，所以中斷的建立在兩邊都會阻擋同名實例的其他寫入。
  `ihctl.exe <workspace> create-recover <request-id>` 只用請求 ID 也能續做。
- Agent 測試把 `parent` 指向隔離工作區的 `instances/Agent/<project>`，不要指向 Human 伺服器的資料夾。
  Human 伺服器也用同樣的兩個指令建立，名稱與連接埠不受其他限制。

下列範例需要 PowerShell 7.3 以上；Windows PowerShell 5.1 傳給原生程式的 JSON 會遺失引號。

```powershell
$draft = @{
    name = 'purpur-agent'; port = $port; parent = 'instances/Agent/Lobby'
    source = @{ kind = 'official'; family = 'PURPUR'; minecraft = '26.3' }
} | ConvertTo-Json -Compress
$preview = & $ihctl $workspace create-preview $draft | ConvertFrom-Json
$preview.target
$confirmation = $preview.confirmation | ConvertTo-Json -Depth 8 -Compress
& $ihctl $workspace create-confirm create-purpur-agent $confirmation
```

### Agent 測服的測試準備

草稿加入任一個測試準備欄位（`permissionJar`、`pluginJar`／`pluginSha256`、`worldType`、`profile`）時，建立流程另外：

- 安裝測試權限插件與專案插件，安裝前核對 SHA-256；設定世界類型（`Flat` 使用固定的平坦地形）。
- 在伺服器資料夾寫入 `prepare.json`，記錄用途（目的地在 `instances/Agent` 底下為 `Agent`，其他為 `Human`）、
  專案（上層資料夾名稱）、實例名稱、連接埠、核心、世界類型、插件雜湊、測試管理員人數、設定組與請求 ID。
  診斷、重建與舊版都讀這份紀錄。
- 目的地在 `instances/Agent` 底下時，`server.properties` 從內建預設值產生，不套用工作區的初始化設定，避免測試結果受設定影響。
- 同時要求測試管理員與 `permissionJar` 時，LuckPerms 資料寫在這份插件旁，不另外需要工作區的 LuckPerms 下載。

預覽回覆的 `preparation` 列出 `permissionSha256`、`pluginSha256`、`worldType` 與 `profile`。

```powershell
$draft = @{
    name = 'lobby-agent'; port = $port; parent = 'instances/Agent/Lobby'
    source = @{ kind = 'local'; path = $paperJar }
    permissionJar = $luckPermsJar; pluginJar = $pluginJar; pluginSha256 = $pluginSha256
    worldType = 'Flat'; testAdministrators = $true
} | ConvertTo-Json -Compress
```

#### Agent 建服設定組

`profile` 使用工作區 `profile-assets/<profile>/` 內事先放好的固定檔案。`create-preview` 補上草稿省略的欄位：
`source` 改為設定組的 `server.jar`、`permissionJar` 改為設定組的 `luckperms.jar`；`port` 省略或為 `0` 時選一個空閒的
loopback 埠（重建時沿用已登記的埠）。補上的值會出現在 `confirmation`，確認時在工作區的埠登記鎖內再次核對。
核心雜湊與設定組不符時回報 `AgentProfileCoreMismatch`；素材目錄不存在時回報 `AgentProfileAssetsUnavailable`。

| `profile` | 核心 | `<workspace>/profile-assets/<profile>/` |
| --- | --- | --- |
| `paper-26.3` | Paper 26.3 build 205 | `server.jar`、同版 `mojang.jar`、LuckPerms Bukkit 5.5.85 命名為 `luckperms.jar` |
| `spigot-1.8.8` | Spigot 1.8.8 已核對 BuildTools 產物 | `server.jar`、LuckPerms Bukkit 5.4.145 命名為 `luckperms.jar` |

設定組不下載核心或安裝 Java；Java 與其他新伺服器一樣用全域 Java。

```powershell
$draft = '{"name":"paper-agent","parent":"instances/Agent/Lobby","profile":"paper-26.3"}'
$preview = & $ihctl $workspace create-preview $draft | ConvertFrom-Json
$preview.confirmation.draft.port
& $ihctl $workspace create-confirm create-paper-agent ($preview.confirmation | ConvertTo-Json -Depth 8 -Compress)
& $ihctl $workspace agent-list
```

#### 重建 Agent 測服

草稿加入 `"replace": true`，並使用與原測服相同的 `name`、`parent` 與 `port`，可以就地重建一台 Agent 測服。
只接受 `instances/Agent` 底下、有 `prepare.json`（用途 `Agent`、識別碼與名稱相同）的已停止伺服器；
Human 伺服器、一般匯入與無法核對原身分的實例不能重建（`AgentRebuildRequiresAgentFolder`、
`AgentRebuildRequiresPreparedInstance`、`AgentRebuildIdentityChanged`）。執行中時回報 `InstanceNotConfirmedStopped`。

- 程式先核對舊實例與新素材，再封存原資料夾、登記與最後的工作階段。完成時新副本保持停止，沿用原登記的 JVM、計時與自動重啟設定。
- 封存位於工作區的 `agent-rebuild-archives/<request-id>`，回覆包含封存路徑（`archive`）。
- 重建發布途中中斷時，用同一個 `request-id` 與相同的 `confirmation` 重送（或 `create-recover <request-id>`）即可續做。
  待完成的交易會阻擋這台實例的啟動及相關寫入。若重建尚未進入發布就失敗，原資料夾保持原狀。
- 收到 `ResultUnconfirmed` 且沒有待發布紀錄時，代表重建在登記交易前中斷：原測服不變，`staging` 保留給調查，
  確認原實例完整後用新的請求 ID 再試。

#### 舊版 `prepare` 與依位置傳值的 `create`

1.4.0 移除 `prepare` 與依位置傳值的 `create`（#144），Human 伺服器也不再需要登記名稱與連接埠。呼叫這兩個指令會回報 `CommandRemoved`。
已由 `prepare` 建立的伺服器與它的 `prepare.json` 照常讀取，也可以用上一節的 `replace` 重建。
升級前由 `prepare` 開始、尚未完成的重建或設定組建立，以 `ihctl.exe <workspace> create-recover <原請求 ID>` 續做。
回退到 1.3.0 時，舊版照常讀取新版建立的登記與 `prepare.json`。

#### Agent 資料夾清冊

`ihctl WORKSPACE agent-list [nextCursor]` 透過常駐 Manager 唯讀列出本工作區 `instances/Agent/<project>/<instance>`。未登記或已移除管理的 Agent 資料夾仍會出現在清冊。查詢不改動 GUI 的實例設定清單。

回應包含版本化的 `schemaVersion`、`items` 與 `nextCursor`。每列提供可供後續檔案管理查詢的資料夾 ID、相對路徑及 `logicalBytes`。大小是檔案長度合計，並非磁碟已配置空間或可回收估計。掃描略過重新解析點，`sizeComplete: false` 表示本次結果僅為已觀察大小。當 `nextCursor` 有值時，繼續傳入該值可讀取下一頁。清冊不提供寫入、移動或刪除操作。

`doctor [managed-id]` 核對工作區、政策與已登記的核心、Java 路徑和連接埠。
`defaults-diff <managed-id>` 回傳預設差異和證據狀態。
核心更新後會核對目前 JAR 是否符合已登記的 SHA-256，再依該核心版本讀回設定。若雜湊不符，回傳 `CoreIdentityChanged`。

共用核心 JAR 驗證以隔離工作區啟用。隔離測試中，
兩台 Paper 可使用同一份已核對的 JAR，同時各自寫入世界與設定。
Paper 26.3 的共用插件 JAR 隔離實驗也可使用同一份唯讀 JAR，各自保存插件資料。
共用插件尚未接入管理器與 GUI。

安裝腳本接受有預先核對 SHA-256 的便攜包，可驗證版本切換、
還原與解除安裝，安裝或解除安裝時須先退出該安裝位置的程序。
RC2 使用系統提供的 Microsoft Visual C++ v14 x64 Runtime。1.0.0 起執行檔靜態連結 Visual C++ 執行階段（`.cargo/config.toml`），不再需要 Visual C++ 可轉散發套件。rc2 Setup 曾把 `vcruntime140.dll` 與 `vcruntime140_1.dll` 放在安裝資料夾；1.0 Setup 更新與解除安裝時會刪除這兩個檔案。GUI 另使用 Windows WebView2。
### Windows 發行版封裝（x64 與 ARM64；1.0.0-rc2 與正式版）

完整步驟（取得 ConPTY 套件、建置、授權通知、ZIP 與 Setup）見 [docs/windows-distribution-licenses.md](windows-distribution-licenses.md) 的「Build a distribution」。
從 repository 根目錄以 PowerShell 7 執行 `./packaging/build-product.ps1 -Release -Architecture <x64|arm64> -ConsoleRuntimeSource <ConPTY .nupkg>`，使用已安裝的 MSVC、Windows SDK 與鎖定的前端依賴。
`-Architecture` 預設 `x64`；`arm64` 建置 `aarch64-pc-windows-msvc`，並從同一個 ConPTY 套件取出 `win-arm64` 的 `conpty.dll` 與 `arm64` 的 `OpenConsole.exe`。
x64 電腦交叉建置 ARM64 需要 Rust 的 `aarch64-pc-windows-msvc` target 與 MSVC 的 ARM64 建置工具；沒有時改在 ARM64 電腦或 CI 建置。
用 `packaging/pack-windows.ps1 -Architecture <x64|arm64>` 將 release 執行檔、已核對的 ConPTY 與授權文件封裝成 ZIP。不要傳入 `-VCRuntimeDirectory`。
腳本核對執行檔的 PE Machine 與 ConPTY 雜湊都屬於該架構，並把架構寫進 ZIP 的 `manifest.json`（沒有這個欄位的舊 ZIP 視為 x64）。
發行檔名一律是 `InstanceHarbor-<版本>-windows-<x64|arm64>.zip` 與 `InstanceHarbor-<版本>-windows-<x64|arm64>-setup.exe`；
輸出檔名以 `InstanceHarbor-` 開頭卻與架構或版本不符時，兩個封裝腳本都拒絕。
`1.0.0-rc2` 與正式版號（例如 `1.0.0`）是發行版：必須附授權通知與啟動說明；正式版另必須包含 `conpty.dll` 與 `OpenConsole.exe`，缺少時拒絕封裝。
`packaging/build-product.ps1 -Release` 沒有 `-ConsoleRuntimeSource`（或環境變數 `IH_CONSOLE_RUNTIME_SOURCE`）時會失敗，詳見「伺服器後台」。
接著用 `packaging/pack-windows-setup.ps1` 傳入 ZIP、預期 SHA-256 和既有 NSIS 編譯器。
Setup 從通過雜湊核對的 ZIP 取得同一套執行檔，架構取自 ZIP 的 `manifest.json`，以 `/DARCH=x64|arm64` 傳給 NSIS（沒有 `ARCH` 時拒絕編譯）。ZIP 使用者請先讀 `WINDOWS-GETTING-STARTED.txt`。

Setup 本身在每台電腦上都是 32 位元 x86 程式，依原生 CPU 架構（`IsWow64Process2`）決定（規則在 `packaging/windows-setup-arch.nsh`，#66）：

| Setup 架構 | x64 電腦 | ARM64 電腦（Windows 11） | ARM64 電腦（Windows 10）或 x86 電腦 |
| --- | --- | --- | --- |
| x64 | 安裝 | 警告後詢問是否仍要安裝；靜默安裝直接繼續 | 拒絕（退出碼 2） |
| arm64 | 拒絕（退出碼 2） | 安裝 | 拒絕（退出碼 2） |

x64 版在 ARM64 電腦上的警告說明：Windows 以模擬執行 x64 程式，InstanceHarbor 與伺服器後台可能變慢、較耗電，部分 Windows 底層元件（例如載入的 DLL）在模擬下可能無法使用，並建議改用 `windows-arm64` 的 Setup。選「否」時退出碼為 4。
Setup 把架構寫在解除安裝登錄的 `Architecture` 值（`x64` 或 `arm64`）；#66 之前的安裝沒有這個值，視為 x64。
已安裝另一個架構時，Setup 先說明「目前是 X 版，會換成 Y 版，工作區、伺服器與設定都會保留」（取消時退出碼為 4，靜默安裝直接繼續），
再照一般更新流程在原範圍與資料夾替換檔案。

Setup 每次執行都先檢查 WebView2 Runtime（登錄的版本號與該版本的 `msedgewebview2.exe` 都要存在，與程式啟動時找到的相同）；缺少時說明要安裝 Microsoft「Evergreen 獨立安裝程式」中與 Setup 相同架構的版本（x64：`linkid=2124701`，ARM64：`linkid=2099616`），
可直接開啟 Microsoft 下載，並在寫入前停止（靜默安裝回傳退出碼 3）。InstanceHarbor 每次啟動也做同樣檢查，
缺少時提示後結束，不會留下沒有視窗的背景程序。
這個提示不需 GUI 啟動即可決定語言：先唯讀讀取將使用的工作區 `preferences.json` 的語言設定；
設為「跟隨系統」或讀不到時，看 Windows 顯示語言，繁體中文（台灣、香港、澳門）顯示繁中，其他一律英文。
Setup 用同一條規則決定語言選擇的預設值（見下面的「語言選擇與完成頁」）。
已安裝時，Setup 比較版本：較舊時詢問是否更新，相同時詢問是否修復（重新安裝程式檔案），
較新時預設拒絕並詢問是否確定退回舊版。工作區資料一律保留；InstanceHarbor 仍在執行時，Setup 不替換檔案。
使用者取消時退出碼為 4。

已安裝的程式仍在執行時（更新或修復），Setup 會先關閉它，不再要求使用者自行關閉：

- 能否繼續只看安裝標記檔 `instanceharbor.install`：GUI、CLI、Manager 與每台伺服器的 Host 都持有它直到結束，
  Setup 能以不共用的方式開啟它時才替換檔案，並持有到替換完成。伺服器台數只用來說明為何等待。
- Setup 把自己的 `ihctl.exe` 解到暫存資料夾，以 `ihctl setup-probe servers|close ...`（`src-tauri/src/setup_probe.rs`）
  呼叫**已安裝版本**的 `ihctl`：用 `list` 讀取預設正式工作區（`%LOCALAPPDATA%/InstanceHarbor/workspaces/default`）
  不是「已停止」的伺服器台數（規則與系統匣「結束」相同）；台數為 0 時請已安裝版本結束 GUI 與 Manager。
  1.1.0 起用 `ihctl <工作區> app-exit`，與系統匣「結束」同一套流程（不詢問，有批次工作或核心更新時回報 `ManagerHasActiveWork`）。
  1.0.0／1.0.1 沒有這個指令，Setup 依已安裝的版本號改用 `manager-exit`，並請使用者自行關閉 GUI 視窗；不會對舊版送出未知指令，也不以視窗標題送關閉訊息。
  2026-11-25 在 Windows Sandbox 實測 1.0.1：Manager 結束後 GUI 不會自行結束，按視窗關閉後縮到系統匣，仍持有標記檔，所以等待頁請使用者從系統匣結束。
- 互動安裝在歡迎頁後顯示「正在關閉 InstanceHarbor」等待頁，每 1.5 秒重新檢查：有伺服器沒有停止時顯示「還有 N 台伺服器沒有停止」；
  台數為 0 但標記檔仍被占用時，說明可能是其他工作區或已不在管理範圍的伺服器。Setup 不替使用者停止伺服器，
  等待頁只提供「開啟 InstanceHarbor」與「取消」；取消時退出碼為 4，不改動已安裝的檔案。標記檔釋放後自動進入安裝頁。
- 靜默安裝（`/S`）不等待伺服器：有伺服器沒有停止或狀態讀不到時立即失敗，退出碼為 5，不改動已安裝的檔案。
  伺服器都已停止時自動關閉 GUI 與 Manager，最多等 30 秒標記檔釋放，仍被占用時退出碼為 2。
- 等待頁各狀態的文字對應（`packaging/windows-setup-close.nsh`）由 `tests/verify-windows-setup-version.ps1` 一併驗證。版本順序、架構規則（`tests/windows-setup-arch.nsi`）與 WebView2 偵測由 `tests/verify-windows-setup-version.ps1 -Compiler <makensis.exe>` 驗證。
Windows WebView2 與伺服器所需的 Java 由電腦提供。

#### 安裝範圍與位置（#38）

新安裝時，Setup 在歡迎頁後詢問安裝範圍，再顯示資料夾頁。規則在 `packaging/windows-setup-scope.nsh`。

| 範圍 | 預設資料夾 | 權限 | 解除安裝登錄與「開始」捷徑 |
|---|---|---|---|
| 只為目前使用者安裝（預設） | `%LOCALAPPDATA%\Programs\InstanceHarbor` | 不需要系統管理員權限 | `HKCU`、目前使用者的「開始」 |
| 為這台電腦的所有使用者安裝 | `%ProgramFiles%\InstanceHarbor` | 安裝、更新、修復與解除安裝都需要 UAC 確認 | `HKLM`、所有使用者的「開始」 |

- 兩種範圍的工作區都在每位使用者自己的 `%LOCALAPPDATA%\InstanceHarbor`。Setup 只計算執行 Setup 的使用者預設工作區裡的伺服器台數。
  一般使用者以**另一位系統管理員的帳密**核准 UAC（over-the-shoulder）時，提升權限的 Setup 以那位系統管理員的身分執行，
  讀不到原使用者的工作區：等待頁不會顯示原使用者的伺服器台數，只會等安裝檔案被釋放（依程式邏輯，靜默安裝最多等 30 秒後退出碼 2，不改動檔案），
  所以請原使用者先停止伺服器並結束 InstanceHarbor。等待頁的「開啟 InstanceHarbor」可能以那位系統管理員的身分開啟。
  這個情境沒有自動化驗證。
- Setup 一律以一般權限啟動（`RequestExecutionLevel user`），所以 GUI 的自動更新（#65）可以直接啟動它。
  需要所有使用者範圍時，Setup 以 `runas` 重新啟動自己並等待那份 Setup 結束，再以它的退出碼結束。
  使用者拒絕 UAC 時不做任何變更，退出碼為 4；無法提升權限時退出碼為 2。範圍頁在沒有系統管理員權限時，
  「下一步」按鈕顯示 UAC 盾牌圖示；提升權限的那份 Setup 從資料夾頁繼續。
  以系統管理員權限執行的 Setup 不會用系統管理員權限開啟 InstanceHarbor：等待頁的「開啟 InstanceHarbor」改由 Explorer 開啟「開始」捷徑；
  完成頁的「啟動 InstanceHarbor」見「語言選擇與完成頁」。
- 資料夾必須是本機磁碟上的完整路徑，不能是磁碟根目錄、相對路徑或網路資料夾；已有任何檔案（包含隱藏檔）的資料夾一律拒絕，
  所以解除安裝只刪除 Setup 安裝的檔案，之後才加入的檔案與資料夾會保留。
  - 只為目前使用者：拒絕 `Program Files`、`Program Files (x86)` 與 Windows 資料夾（即使 Setup 有系統管理員權限），
    並實際試著建立資料夾與一個檔案，失敗時拒絕；試完只移除試驗時建立的資料夾。
  - 所有使用者：拒絕使用者設定檔資料夾（`C:\Users` 底下）內的位置。選在 `Program Files` 以外時，Setup 把新資料夾的擁有者設為
    Administrators，移除繼承的權限，只給 SYSTEM 與 Administrators 完整控制、Users 讀取與執行。之後的更新會以系統管理員權限執行
    已安裝的 `ihctl.exe`，所以不能讓一般使用者替換它。上層資料夾若允許一般使用者改名或刪除子資料夾，仍可能被替換；
    建議使用 `Program Files`。
- 更新、修復與降級沿用已登記的範圍與資料夾，不再詢問。要更換範圍或資料夾，需要先解除安裝。
  已有另一種範圍的安裝、`/D=` 指向已登記以外的資料夾，或兩種範圍同時有登記時，Setup 說明原因並拒絕（退出碼 2）。
  無法核對的舊安裝（未登記但預設資料夾有 InstanceHarbor 檔案，或任一範圍的「開始」捷徑已存在）同樣拒絕。
- 所有使用者範圍的安裝也會被**其他使用者**的 GUI、Manager 與 Host 占用。等待頁與靜默安裝逾時的訊息會說明這件事；
  Setup 無法讀取或關閉其他使用者的程式，只能等它們結束。
- 靜默安裝參數：`/S` 靜默；`/CurrentUser` 或 `/AllUsers` 指定新安裝的範圍（兩者同時使用時拒絕）；`/D=<資料夾>` 指定新安裝的資料夾，
  必須是最後一個參數且不加引號；不是完整路徑的 `/D=` 會被 NSIS 本身忽略，Setup 改用該範圍的預設資料夾。例如 `InstanceHarbor-<版本>-windows-x64-setup.exe /S /AllUsers /D=D:\Apps\InstanceHarbor`。
  更新時可以省略範圍與資料夾；指定時必須與已登記的相同。`/Elevated`、`/Continue` 與 `/Lang=` 只供 Setup 提升權限時內部使用。
- 解除安裝程式依自己所在的資料夾核對 `HKCU` 或 `HKLM` 的登錄；所有使用者範圍沒有系統管理員權限時，同樣以 UAC 重新啟動自己。

#### 語言選擇與完成頁（#149、#148）

- 每次互動執行 Setup（新安裝、更新、修復與降級）都先顯示語言選擇對話框（NSIS 內建的 LangDLL），選項為 English 與繁體中文，不記住上次的選擇。
  預設值依 Windows 顯示語言：繁體中文（zh-TW、zh-HK、zh-MO）預設繁體中文，其他一律 English。按「取消」時不做任何變更，退出碼為 4。
  `/S` 不顯示對話框，直接用預設規則。
- 選擇的語言套用到所有頁面與訊息框。NSIS 在 `.onInit` 結束後才把 `$LANGUAGE` 套用到訊息，所以 `.onInit` 只決定語言；
  互動執行時，架構、WebView2、範圍與版本的檢查和詢問（`Prepare`）改在 `.onGUIInit` 執行，靜默執行時仍在 `.onInit` 執行。
  提升權限的那份 Setup 由 `/Lang=<語言 ID>` 沿用第一份的選擇，不再詢問。
- 解除安裝程式不詢問語言，依同一條 Windows 顯示語言規則顯示頁面（其訊息框目前只有英文）。
- 安裝完成後顯示完成頁，標題與說明依這次是新安裝、更新、修復或降級而不同，並有預設勾選的「啟動 InstanceHarbor」。
  按「完成」時勾選才啟動 InstanceHarbor（`--stable-default`，與「開始」捷徑相同），未勾選只結束 Setup，退出碼都是 0。
  安裝中途失敗時不顯示完成頁。`/S` 不顯示完成頁，也不啟動 InstanceHarbor。
- 啟動 InstanceHarbor 時不讓它繼承系統管理員權限：
  - 沒有系統管理員權限的 Setup（只為目前使用者安裝）直接啟動安裝資料夾的 `InstanceHarbor.exe`。
  - 經 UAC 提升權限的那份 Setup 不自己啟動，以內部退出碼 6 結束；等待它的第一份 Setup 以登入使用者的一般權限，
    啟動 `HKLM` 登錄的安裝資料夾中的 `InstanceHarbor.exe`，再以退出碼 0 結束。一般使用者以另一位系統管理員帳密核准 UAC 時，也由原使用者啟動。
  - 使用者自己以系統管理員身分執行的 Setup（例如「以系統管理員身分執行」，沒有第一份 Setup 可以代為啟動）改由 Explorer 開啟「開始」捷徑，
    與等待頁的「開啟 InstanceHarbor」相同。
- GUI 的自動更新（#65）啟動 Setup 時沒有參數，所以更新結束時保持勾選即可回到 InstanceHarbor。

驗證方式：

- `src/console-runtime.test.mjs` 檢查語言對話框、`.onInit` 不顯示訊息框、`/Lang=` 傳遞與完成頁的啟動方式。
- `tests/verify-windows-setup-version.ps1 -Compiler <makensis.exe>` 一併編譯 `tests/windows-setup-scope.nsi`，在主機上檢查範圍決策與資料夾規則
  （只在暫存資料夾建立與刪除資料夾，Program Files 與 Windows 資料夾在寫入前就被拒絕）。
- `tests/acceptance/verify-windows-setup-scope.ps1` 是 Windows Sandbox 驗收，**不在主機安裝任何東西**。它以 `packaging/pack-windows-setup.ps1`
  從已核對的 ZIP 建立 Setup，另以同一份檔案建立下一個修補版號的 Setup，寫出 `.wsb` 並啟動 Sandbox，最後列出 PASS／FAIL：

  ```powershell
  ./tests/acceptance/verify-windows-setup-scope.ps1 -Compiler <makensis.exe> -Package <ZIP> -PackageSha256 <SHA-256> -FakeServer <controlled-server.exe> -SandboxFix <含 Install-CjkFonts.ps1 的資料夾> -PreviousSetup <已發布的 -setup.exe> -Evidence <新資料夾>
  ```

  `-SandboxFix` 是維護者的 Sandbox 修正資料夾（繁中字型連結與可用的 WebView2），唯讀對映到 Sandbox 的 `C:\CjkSetup`，
  並在登入時先執行它。`-PreviousSetup` 是已發布的 Setup（例如 1.3.0，先核對它與 GitHub release 公布的 SHA-256），用來驗證從該版更新；
  省略時這幾個案例記為 SKIP。`-OnlyUac` 只跑下面的第二階段；`-OnlyExtra` 只跑英文介面、UAC 按「否」與一般使用者這幾組案例
  （與 `-OnlyUac` 一起使用時只跑後兩組）；`-OnlyFinish` 只跑兩個階段的語言選擇與完成頁案例。

  `-FakeServer` 是 `tests/controlled-server.rs` 編譯出的測試替身（見 `tests/acceptance/verify-resident-manager.ps1`）。Sandbox 沒有 Visual C++ 執行階段，必須以 `rustc --edition 2021 -C target-feature=+crt-static tests/controlled-server.rs -o <資料夾>\java.exe` 靜態連結編譯；動態連結的替身在 Sandbox 內無法啟動，伺服器相關案例會以 `JavaProbeFailed` 失敗。
  Sandbox 帳號預設是已提升權限的系統管理員，UAC 關閉；第一階段在這個狀態驗證兩種範圍的安裝、修復、更新、降級、執行中等待、
  其他使用者占用、資料夾規則、互動頁面與解除安裝；每個互動 Setup 都先回答語言對話框，安裝後經過完成頁。
  語言與完成頁案例：Sandbox 顯示繁體中文時預設選繁體中文，另以三份測試用 Setup（腳本在 `-Evidence` 內把讀取顯示語言的那一行
  換成 en-US、zh-HK、zh-CN 後編譯，只供測試、不會發布）核對其他顯示語言的預設值；選 English 後歡迎頁、範圍頁、更新詢問與完成頁都是英文，
  預設繁中時修復詢問與完成頁是繁中；完成頁勾選時按「完成」會啟動 InstanceHarbor，未勾選不啟動；`/S` 不顯示對話框與完成頁、不啟動；
  有 `-PreviousSetup` 時，從該版在 InstanceHarbor 開著時以 CreateProcess（與 GUI 更新相同）更新，完成後重新開啟。
  最後選 English 核對範圍頁、資料夾頁、等待頁與錯誤訊息的英文文字。
  接著腳本開啟 UAC 並重開 Sandbox，第二階段以 medium integrity 執行：
  一般權限的目前使用者安裝、經 UAC 的所有使用者安裝（先設為不詢問直接提升）、以 CreateProcess 啟動的更新、解除安裝、
  範圍頁提升權限後由資料夾頁接續；完成頁案例確認目前使用者安裝、經範圍頁的所有使用者安裝與從 `-PreviousSetup` 更新所有使用者安裝後，
  啟動的 InstanceHarbor 都不是 elevated（權杖 `TokenElevation` 為 0、medium integrity），提升權限的那份 Setup 沿用選擇的語言
  （已提升權限的視窗不接受 medium 程序的操作，由已提升的小幫手代按，記錄在 `run.log` 的 `elevated driver`）。再改為需要確認：UAC 確認視窗出現，由已提升的小幫手結束確認視窗（「無法以系統管理員權限啟動」、退出碼 2）。
  之後腳本以這個工作階段 `winlogon.exe` 的 SYSTEM 權杖啟動 SYSTEM 小幫手（`C:\ih-agent`）：UAC 確認視窗以 SYSTEM 執行，
  只有同等級的程序能按它的按鈕。小幫手以 UI Automation 按「否」（Windows 回傳 `ERROR_CANCELLED`：中英文都顯示「沒有取得確認」，
  互動時留在範圍頁，靜默時退出碼 4），也記錄確認視窗的文字。接著以一般使用者帳號（以帳密啟動的程序）執行 Setup：
  自動拒絕時退出碼 2；要求輸入認證時按「否」退出碼 4。一般使用者的 PowerShell 內不要用 `Start-Process -Wait` 等待 Setup，
  Windows PowerShell 5.1 的 `-Wait` 會連子程序一起等，曾讓這個案例看起來停住；改用 `Process.Start` 與 `WaitForExit`。
  以另一位系統管理員帳密核准（over-the-shoulder）沒有自動化：小幫手能把密碼填進確認視窗，但確認視窗仍回報密碼錯誤，
  所以這個情境依「安裝範圍與位置」的說明手動驗證。
  證據寫在 `-Evidence\out`（`run.log`、截圖、`consent-helper.txt`、`consent-agent.log`、`watch-*.log`）。截圖只有在主機上看得到 Sandbox 視窗時才有內容，
  UAC 確認視窗本身也不會出現在截圖裡，所以檢查以 `run.log` 與 `consent-agent.log` 記錄的視窗文字為準。
  主機上監看 `run.log` 時不要讓檔案一直開著（例如 `tail -f`）：Sandbox 寫不進去，腳本會在重試後停止；改用短暫讀取。
  字型修正腳本重開 Sandbox 後偶爾不會再執行登入指令，這時 `run.log` 不會出現，關閉 Sandbox 重跑即可；
  登入指令啟動後又停止時，原因寫在 `started.txt`。

#### 安裝位置與工作區

Setup 預設安裝在 `%LOCALAPPDATA%/Programs/InstanceHarbor`（所有使用者範圍為 `%ProgramFiles%/InstanceHarbor`），在「開始」與已安裝的應用程式中登記為 InstanceHarbor。
雙擊便攜版或已安裝的 `InstanceHarbor.exe`，預設使用 `%LOCALAPPDATA%/InstanceHarbor/workspaces/default`。
以腳本直接啟動時，`IH_WORKSPACE` 可指定已初始化的工作區。Setup 建立的「開始」捷徑固定使用正式預設工作區。
需要隔離多個候選時，請明確指定各自的工作區。這個版本第一次啟動會建立預設工作區，不會自動遷移舊版資料。

解除安裝前先從 GUI 正常停止各台伺服器，再從系統匣選「結束」，一併關閉 GUI 與該工作區的 Manager。
也可以改用該安裝的 `ihctl.exe WORKSPACE manager-exit`。
卸載會保留工作區與日誌。要測試回退可先備份工作區，解除安裝 Setup，再用已驗證的舊 ZIP 開啟同一工作區。
便攜安裝可用 `packaging/install-windows.ps1 -Action Rollback` 切回已安裝的前一版，包含 GUI 檔名仍為 `instanceharbor-v2.exe` 的候選。保留工作區中的新舊設定，重開後先核對再啟動伺服器。

### 同時使用正式版與開發版

在 repository 根目錄執行 `npm run dev` 或 `./scripts/launch-development.ps1`。第一次會建置開發版，
並依 checkout 路徑建立專用工作區。後續會使用同一工作區。從 Windows「開始」的 Setup 捷徑啟動時，
會使用正式版與正式預設工作區。兩版可同時開啟，再次啟動同一版時會定位該版原視窗。

正式版使用 `dist` 與 Rust `release`，開發版使用 `dist-dev` 與 Rust `dev-channel`。
開發版的執行檔為 `InstanceHarborDev.exe`，使用 `%LOCALAPPDATA%/InstanceHarbor Dev`。其工作區、設定、WebView2 與日誌都在該目錄下。

開發版依工作區分開 GUI，讓多個 Agent 可以同時驗收不同工作區。正式版不變，一次只開一個 GUI。

| 項目 | 正式版 | 開發版 |
|---|---|---|
| 單一執行個體鎖 | `Local\InstanceHarbor-GUI` | `Local\InstanceHarbor-GUI-Dev-<工作區鍵>`，同一工作區仍只能開一個 GUI |
| 重複啟動 | 叫出原視窗 | 只叫出同一工作區的視窗（以執行檔與含工作區的視窗標題比對） |
| WebView2 資料 | `InstanceHarbor\webview` | `InstanceHarbor Dev\webviews\<工作區名稱>` |
| 工作列身分（AppUserModelID） | Windows 預設 | `local.instanceharbor.dev.<工作區鍵>`，每個工作區一個工作列按鈕 |
| 工作列右鍵清單（Jump List）的程式名稱 | 安裝捷徑的名稱 | `InstanceHarbor Dev — <工作區名稱>`。主視窗以 `SHGetPropertyStoreForWindow` 設定 `System.AppUserModel.RelaunchDisplayNameResource` 與 `RelaunchCommand`，只存在視窗上，不寫登錄也不建捷徑；從清單點名稱重新開啟時沒有 `IH_WORKSPACE`，會提示改用啟動腳本 |
| 主視窗、工作列、系統匣提示、訊息框 | `InstanceHarbor` | `InstanceHarbor Dev — <工作區名稱>` |
| 伺服器後台視窗 | 原標題 | 原標題後加上 `[InstanceHarbor Dev — <工作區名稱>]` |
| 側欄名稱、「關於與更新」 | `InstanceHarbor` | 側欄第一行 `InstanceHarbor Dev`，第二行工作區名稱；「關於與更新」另列「開發工作區」與 Git commit |
| GUI 診斷紀錄 | `InstanceHarbor\logs` | `InstanceHarbor Dev\logs\<工作區名稱>`，同時開著的 GUI 不會互搶寫入鎖與 16 MiB 容量上限 |
| 應用程式圖示（執行檔、工作列、Alt+Tab、標題列、系統匣、側欄） | 藍色 | 紅色，形狀相同 |

`<工作區名稱>` 是工作區資料夾名稱；`<工作區鍵>` 是名稱轉小寫後的 FNV-1a 64 位元雜湊（16 位十六進位），
讓鎖名稱與 AppUserModelID 長度固定。實作集中在 `src-tauri/src/desktop_channel.rs`。
1.0.1 以前的開發版把所有工作區的 WebView2 資料放在 `InstanceHarbor Dev\webview`，GUI 診斷紀錄直接放在 `InstanceHarbor Dev\logs`；這兩處的舊資料不再使用，可以手動刪除。

需要重新建置開發版，或手動指定另一個開發工作區時，可使用下列入口。

```powershell
./scripts/launch-development.ps1 -Build
$devWorkspace = Join-Path $env:LOCALAPPDATA 'InstanceHarbor Dev/workspaces/my-feature'
./scripts/launch-development.ps1 -Workspace $devWorkspace -Initialize
```

開發工作區必須是 `%LOCALAPPDATA%/InstanceHarbor Dev/workspaces` 的直接子目錄，
名稱可使用英數、連字號和底線。開發版 GUI 缺少 `IH_WORKSPACE` 或工作區不在此目錄時拒絕啟動。
開發版 CLI 也要求明確傳入同範圍的工作區。正式版拒絕開發資料目錄，Manager 仍按工作區路徑區分。

Rust 測試要在兩種設定下各跑一次，開發版專屬行為只在加上 feature 時編譯：

```powershell
cargo test --offline --locked --manifest-path src-tauri/Cargo.toml
cargo test --offline --locked --manifest-path src-tauri/Cargo.toml --features development-channel
```

測試夾具把臨時工作區建在系統暫存資料夾。只有本 crate 的單元測試（`cfg(test)`）會讓開發版以正式版規則檢查暫存資料夾內的工作區；
任何執行檔都不編譯這段，所以實際執行時的開發版限制不變。位置規則本身由 `desktop_channel` 的測試以假的 LocalAppData 在兩種設定下驗證，
不會建立或改動真正的 `InstanceHarbor Dev` 資料夾。
兩版同時啟動伺服器時，請為各工作區使用獨立副本，並為每台伺服器指派不同的系統連接埠。

#### 開發版紅色圖示

開發版的圖示由正式版的藍色圖示只轉動色相（+140°）產生，飽和度、亮度、透明度與 ICO 內每個尺寸都不變：

| 正式版（藍） | 開發版（紅） | 使用位置 |
|---|---|---|
| `src-tauri/icons/icon.ico` | `src-tauri/icons/icon-dev.ico` | 執行檔資源 32512（檔案總管、捷徑、解除安裝清單、系統匣）與 Tauri 預設視窗圖示（標題列、工作列、Alt+Tab） |
| `src/assets/instanceharbor-brand.png` | `src/assets/instanceharbor-brand-dev.png` | 側欄品牌圖 |

每個通道用哪些圖檔只記在 `src-tauri/icons/channels.json`（#116），其他地方一律讀它，不各自寫圖檔路徑：

| 使用處 | 如何取得 |
|---|---|
| 執行檔資源（`InstanceHarbor.exe`、`InstanceHarborDev.exe`、`ihctl.exe`） | `build.rs` 經 `src-tauri/src/app_icon.rs` 的 `for_channel` 取得 ICO，交給 tauri-build 嵌入 |
| 主視窗與原生 Console 檢視器視窗的標題列、工作列、Alt+Tab | `build.rs` 把同一個 ICO 寫進 `TAURI_CONFIG` 的 `bundle.icon`；`main.rs` 的 `tauri_context()` 是唯一的 `generate_context!`，兩種視窗都用它的預設視窗圖示 |
| Manager 系統匣 | `manager_tray.rs` 以 `app_icon::resource_id()` 讀執行檔資源 |
| 捷徑、解除安裝清單 | 指向執行檔，顯示執行檔資源 |
| 側欄品牌圖 | `vite.config.ts` 的 `brandLogoAlias` 依 Vite mode 讀 manifest，元件只匯入 `@brand-logo` |
| 建置檢查與紅色圖產生 | `packaging/verify-app-icon.ps1 -Channel`、`packaging/build-product.ps1`、`packaging/generate-development-icons.py` 讀 manifest |
| Setup 安裝程式圖示 | 例外：Setup 只建置正式版，`packaging/windows-setup.nsi` 仍直接寫藍色 ICO |

Windows 主控台後援（`Window` 層級，真正的 console 視窗）由 Windows 繪製，顯示主控台主機的圖示，不在本表範圍。

建置時自動選用，不需要手動切換：`build.rs` 依 `development-channel` feature 選 ICO，
`packaging/build-product.ps1 -Development` 以 Vite mode `development-channel` 建置前端，`vite.config.ts` 據此選側欄圖。

`tauri.conf.json` 沒有 `bundle.icon` 時，tauri-codegen 2.6 一律把 `icons/icon.ico` 編進執行檔當預設視窗圖示，
與嵌入的執行檔資源無關；所以 #116 之前開發版的系統匣與執行檔是紅色，標題列、工作列與 Alt+Tab 卻是藍色。

更換藍色圖示後，在 repository 根目錄重新產生紅色版並一起提交（只用 Python 標準函式庫）：

```powershell
python packaging/generate-development-icons.py
python packaging/generate-development-icons.py --check
```

`--check` 確認紅色檔只改了色相、尺寸與目錄欄位相同，並確認藍色版仍是藍色、紅色版是紅色。
要調整紅色深淺，修改腳本的 `HUE_SHIFT_DEGREES` 後重新產生。

防止正式版誤用紅色圖示的檢查：

- `cargo test` 的 `app_icon` 測試：嵌入的 ICO 與 `TAURI_CONFIG` 的 `bundle.icon` 都是該通道在 manifest 的 ICO，兩通道的 ICO 尺寸相同但內容不同。
- `cargo test` 的 `window_icon_tests`：`tauri_context()` 的預設視窗圖示在正式版是藍色、開發版是紅色。
- `node --test src/channel-icons.test.mjs`：除了 manifest、Markdown 文件與 Setup，任何受版控的檔案寫出圖檔名或資源編號就失敗；
  Rust 程式只能有一個 `generate_context!`，設定圖示的呼叫只能是系統匣經 `app_icon` 的那一處。新增顯示圖示的地方時，向 `app_icon.rs`（Rust）或 manifest（其他語言）取得。
- `packaging/build-product.ps1` 建置後以 `packaging/verify-app-icon.ps1 -Channel` 讀出 `InstanceHarbor.exe`（或 `InstanceHarborDev.exe`）與 `ihctl.exe` 內嵌的圖示，
  逐位元組比對該版本應使用的 ICO；並確認前端只含該版本的側欄圖。不符時建置失敗。

讀出執行檔內嵌的圖示並另存為 ICO，再產生紅藍對照圖：

```powershell
./packaging/verify-app-icon.ps1 -Binary <正式版 exe> -Export $env:TEMP/product.ico
./packaging/verify-app-icon.ps1 -Binary <開發版 exe> -Export $env:TEMP/development.ico
python packaging/generate-development-icons.py --comparison $env:TEMP/icon-comparison.png --product $env:TEMP/product.ico --development $env:TEMP/development.ico
```

### 版本與 commit

建置時把 Git commit 前七碼寫進 `InstanceHarbor.exe`（開發版為 `InstanceHarborDev.exe`）與 `ihctl.exe`。
工作目錄有未提交的變更（包括未追蹤的檔案）時加上 `-dirty`，例如 `33dfd35-dirty`。
沒有 Git 或不在 Git checkout 時，值為 `unknown`，建置不會失敗。

- `packaging/build-product.ps1` 讀取 `git rev-parse HEAD` 與 `git status --porcelain`，把結果放進 `IH_BUILD_COMMIT` 傳給 Rust 建置，
  建置後確認 `ihctl --version` 報告同一個值，並寫入 `build-manifest.json` 的 `commit`。
- 直接執行 `cargo build` 時，`src-tauri/build.rs` 自己向 Git 查詢。它在 commit、切換分支或暫存變更後重新查詢，
  但只修改檔案、沒有暫存時不會重新查詢，所以 `-dirty` 可能沒有更新。需要準確的值時使用 `packaging/build-product.ps1`。
- 手動設定 `IH_BUILD_COMMIT` 時，值必須是七位小寫十六進位（可加 `-dirty`）或 `unknown`，否則 Rust 建置失敗。

`ihctl --version` 輸出 `InstanceHarbor CLI 1.0.0 (33dfd35)`，開發版為 `InstanceHarbor Dev CLI 1.0.0 (33dfd35)`。
「應用程式設定」→「關於與更新」（最後一個分頁）由上而下顯示版本、Git commit、開發工作區（只有開發版）、最新版本與其按鈕、上次檢查、作者、GitHub 儲存庫與回報問題的按鈕、授權條款與第三方授權通知的按鈕，最下方是「更新設定」（更新通道、啟動時自動檢查更新）。「儲存設定」與「還原變更」只處理「更新設定」的兩項，其他資訊不會讓頁面變成未儲存。
GitHub 按鈕用預設瀏覽器開啟固定的 `https://github.com/Command1264/InstanceHarbor` 與其 `/issues`，頁面只傳送連結名稱，不傳送網址。
授權按鈕用記事本開啟執行檔旁的 `LICENSE` 與 `THIRD-PARTY-NOTICES.txt`。開發版與本機建置沒有這兩個檔案，按鈕會停用。
GUI 診斷紀錄的 `gui-start` 事件也記錄 `commit`。

### 應用程式更新

「應用程式設定 → 關於與更新」檢查 GitHub Releases 是否有比目前更新的 InstanceHarbor（#65），由使用者決定是否下載與安裝。
不會自動下載或安裝。

- **更新通道**：「正式版」（預設）只看正式版；「預發行版（包含正式版）」也看預發行版。版號支援預發行字尾，
  依 SemVer 排序，字尾中的數字以數值比較，所以 `1.0.0-rc2` < `1.0.0-rc10` < `1.0.0`、`1.1.0-rc.1` < `1.1.0`
  （`src-tauri/src/app_version.rs`）。標為正式版但版號有預發行字尾的 Release 也不會出現在正式版通道。
- **不建議降級**：只提示比目前版本新的版本。從預發行通道切回正式版、目前版本比最新正式版新時，不提示任何更新。
- **查詢**：只送一個 `GET https://api.github.com/repos/Command1264/InstanceHarbor/releases?per_page=10`，
  經 Windows 內建的 `curl.exe`（與核心查詢相同的 `core_source::fetch_status`：不讀使用者的 curl 設定、只允許 HTTPS、
  連線 4 秒、總計 8 秒、回應最多 4 MiB、不重試）。User-Agent 為 `InstanceHarbor/<版本>`，不附帶使用者或工作區資料。
  略過草稿與不是版號的 tag。
- **自動檢查**：預設開啟，GUI 啟動時檢查，24 小時內最多一次（以上次開始檢查的時間計算；系統時間被調回時視為到期）。
  可在設定頁關閉，關閉後「立即檢查」仍可用。Manager 與 Host 不檢查。自動檢查安靜執行，不顯示進度。
- **失敗**：沒有網路、逾時、GitHub 限制次數（403／429）或回應無法讀取時不跳出視窗，也不阻擋其他操作；
  只在「關於與更新」的「上次檢查」下顯示失敗原因。上次成功的結果保留；檢查失敗時不會顯示「已是最新版本」。
- **通知**：「關於與更新」顯示「有新版本 X」（預發行版為「有新的預發行版 X」）和「開啟發行頁面」按鈕；
  側欄的產品名稱下方顯示「新版本 X」，按下後開啟「關於與更新」分頁，不擋任何操作。
  「開啟發行頁面」只把 tag 傳給 `open_update_release`，由後端核對版號格式後組成
  `https://github.com/Command1264/InstanceHarbor/releases/tag/<tag>`，頁面不傳送網址。
- **選擇檔案**：依「平台 × 架構 × 安裝方式」選 Release asset。平台與架構有 `windows-x64` 與 `windows-arm64`
  （`app_update.rs` 的 `PLATFORMS` 對照表，以執行檔**建置時**的架構決定，#66）。x64 版在 ARM64 電腦上模擬執行時仍選 x64 檔案，
  不會自行換架構；要換成 ARM64 版請手動執行 ARM64 的 Setup。執行檔旁有安裝標記檔
  `instanceharbor.install` 時是安裝版，選 `InstanceHarbor-<版本>-windows-<架構>-setup.exe`；沒有時是便攜版，選
  `InstanceHarbor-<版本>-windows-<架構>.zip`。檔名必須完全相同，下載網址必須是
  `https://github.com/Command1264/InstanceHarbor/releases/download/<tag>/<檔名>`，並且有 `sha256:` 開頭的 `digest`。
  沒有這個檔案時顯示「此版本尚未提供適用於 windows-arm64 的檔案」（依目前架構），不改用其他架構的檔案；檔案在但網址或 SHA-256 不符時顯示不提供。
- **儲存**：設定與上次結果寫在工作區的 `app-update.json`（以 `app-update.lock` 序列化讀改寫），不放進 `preferences.json`，
  所以回退到不認識這些欄位的舊版仍能讀取外觀設定。檔案讀不到或不是 JSON 時視為預設值。
  上次讀到的 Release 清單也存在這裡，所以重開 GUI 或切換通道不必重新查詢。
- **IPC**：`app-update-status`、`app-update-check auto|manual`（`auto` 只在到期時查詢）、`app-update-settings <stable|prerelease> <true|false>`，
  以及下面的 `app-update-download`、`app-update-install`、`app-update-reveal`、`app-update-cleanup`。

下載與安裝（「最新版本」列的第一個按鈕依狀態顯示「下載更新」、「安裝更新」或「開啟所在資料夾」）：

- **下載**（`app-update-download <tag>`）：只下載上次檢查選出的檔案（tag 必須相同，網址與 `digest` 的規則同上）。
  經系統 `curl.exe` 下載：只允許 HTTPS（含轉址，GitHub 會轉到它的檔案主機）、最多轉址 5 次、連線 10 秒、總計 15 分鐘、
  大小上限為 GitHub 公布的大小。先寫成 `<檔名>.part`，大小與 SHA-256 都和 GitHub 公布的相同才改名為正式檔名；
  不符時刪除並回報（「下載的檔案與 GitHub 公布的 SHA-256 不符，已刪除，不會執行」）。同一時間只允許一個下載（`app-update-download.lock`）。
- **位置與清理**：工作區的 `staging/updates/<版本>/<檔名>`，最多保留一個版本：下載新版本前刪除其他版本資料夾。
  GUI 每次啟動先執行 `app-update-cleanup`，刪除版本小於或等於目前版本的資料夾，也就是更新完成後的下一次啟動會刪除安裝檔。
  只處理名稱是版號的資料夾，略過連結與 junction；「清除快取」不處理這個資料夾。
- **安裝版**（`app-update-install <tag>`）：按「安裝更新」先顯示確認視窗（「安裝 InstanceHarbor X？」，說明會關閉 InstanceHarbor 與管理服務、
  有伺服器在執行時安裝程式會等待且不替使用者停止伺服器）。確認後以拒絕寫入的方式開啟檔案，再核對一次大小與 SHA-256，
  持有這個檔案直到 Setup 啟動，所以核對過的檔案就是執行的檔案。之後的流程是 #61 的 Setup：關閉 GUI 與 Manager，有伺服器在執行時顯示台數並等待。
  Setup 尚未簽章，SHA-256 只能證明檔案和 GitHub Release 上的一致。
- **便攜版**（`app-update-reveal <tag>`）：不替換執行中的檔案。核對後用檔案總管開啟所在資料夾並選取 ZIP，
  由使用者結束 InstanceHarbor 後自行解壓縮替換。
- 安裝版與便攜版依執行檔旁是否有 `instanceharbor.install` 判斷；後端拒絕便攜版安裝與安裝版開啟資料夾。

開發版可用下列環境變數改從本機檔案讀取，用來驗收而不連線 GitHub、不下載真正的 Release 檔案。
這兩個環境變數只在 `development-channel` feature 編譯，正式版沒有這段程式。

- `IH_DEV_UPDATE_RELEASES=<JSON 檔>`：Release 清單（格式同 GitHub API 回應）。
- `IH_DEV_UPDATE_ASSETS=<資料夾>`：下載時改從這個資料夾複製同名檔案，之後一樣核對大小與 SHA-256。

### 儲存位置

`%LOCALAPPDATA%` 下，正式版使用 `InstanceHarbor`，開發版使用 `InstanceHarbor Dev`（下表以 `<應用程式資料夾>` 表示）。

| 用途 | 位置 | 說明 |
|---|---|---|
| 工作區 | `<應用程式資料夾>\workspaces\default`（正式）、`InstanceHarbor Dev\workspaces\<名稱>`（開發） | 實例登記、設定、工作紀錄與執行狀態 |
| 測試管理員 | 工作區的 `test-administrators.json` 與 `plugin-cache/luckperms/` | 只存在本機；見「測試管理員權限」 |
| GUI 診斷紀錄 | `<應用程式資料夾>\logs\gui-*.jsonl`（正式）、`InstanceHarbor Dev\logs\<名稱>\gui-*.jsonl`（開發） | 1.0 之前寫在 `<應用程式資料夾>\v2\logs`；舊檔留在原處，可以手動刪除。每個資料夾各有 16 MiB 上限 |
| WebView2 資料 | `<應用程式資料夾>\webview`（正式）、`InstanceHarbor Dev\webviews\<名稱>`（開發） | 啟動腳本已設定 `WEBVIEW2_USER_DATA_FOLDER` 時，正式版改用該資料夾；開發版一律使用左欄位置 |
| Setup 安裝位置 | `Programs\InstanceHarbor`（只為目前使用者）；所有使用者範圍在 `%ProgramFiles%\InstanceHarbor`，兩者都可在新安裝時改選 | 解除安裝登錄 `InstanceHarbor-Desktop`（`HKCU` 或 `HKLM`），安裝租約檔 `instanceharbor.install` |

GUI 診斷紀錄每次啟動寫一組檔案，檔名為 `gui-<GUI 啟動的本機時間 yyyyMMdd-HHmmss>-<PID>-<分段序號>.jsonl`，
例如 `gui-20261125-060415-56824-1.jsonl`。單檔寫到 2 MiB 時，最後一行寫入 `segment-full` 事件與下一段的檔名，
接著在 `-2.jsonl` 繼續記錄。資料夾總量超過 16 MiB 時，從最久沒有寫入、而且不屬於目前這次啟動的 `gui-*.jsonl`
開始刪除，1.0.x 的舊檔名（`gui-<PID>-<奈秒>-<序號>.jsonl`）也一起計算；其他檔案只計入容量，不會被刪除。
目前這次啟動本身寫滿 16 MiB 時，之後的事件不再記錄，GUI 顯示容量上限的提示。
每隔幾秒重複的背景查詢（例如 `core-batch-list`、`jobs`、`core-state`、`world-live-values`）只在第一次與結果改變時寫入；
比較的是筆數與錯誤代碼，不比較回傳值。真的無法寫入（磁碟已滿、沒有存取權）時，GUI 警告並顯示上表的資料夾。

1.0 之前的版本把 WebView2 資料放在 `%LOCALAPPDATA%\local.instanceharbor.v2`（開發版 `local.instanceharbor.v2.dev`）。
裡面只有介面快取，1.0 不再使用，可以手動刪除，或用下面的「清除快取」。`<應用程式資料夾>` 下的 `diagnostics` 與 `lifecycle` 屬於 V1，1.0 不讀寫它們。

#### 清除快取

「應用程式設定 → 清除快取」先列出每一類項目與大小，按「清除快取」並確認後才刪除。只處理下列明確位置：

| 類別 | 位置 | 說明 |
|---|---|---|
| 核心下載暫存 | 工作區 `staging` 內名稱完全符合 `download-<SHA-256>`、`pending-download-<PID>-<時間>`、`core-download-<PID>-<時間>` 的資料夾 | 建立中的工作持有 `download-<SHA-256>.lock`，或寫入暫存的程序仍在執行時，標示為使用中並略過 |
| 舊版介面快取 | `%LOCALAPPDATA%\local.instanceharbor.v2`（開發版 `local.instanceharbor.v2.dev`） | 1.0 以前的 WebView2 資料 |
| 沒有實例使用的共用核心 | 工作區 `shared-cores` 內名稱完全符合 `<SHA-256>.jar` 的檔案 | 只列出 NTFS 檔名只剩共用區自己那一個、也沒有程序開啟的檔案（見「共用核心」）。刪除前在該檔案的鎖下重新核對檔名數量 |
| 介面快取（WebView2） | 上表「WebView2 資料」的位置 | GUI 執行中無法刪除。清除時在工作區寫入 `webview-cache-clear.json`，下次啟動 GUI、WebView2 開啟前刪除；開發版只影響該工作區自己的資料夾。啟動腳本以 `WEBVIEW2_USER_DATA_FOLDER` 指定其他資料夾時不提供清除 |

清單與刪除時都略過連結與 junction，不刪除其他檔名，也不以萬用字元決定目標；`staging` 內的建立暫存（`gui-create-*`）、續做紀錄、`core-prefetch` 與工作區其他資料都不在範圍內。
確認後若清單已變更（例如有新的下載），會要求重新核對。刪除失敗的項目逐項列出原因（檔案使用中、沒有存取權限等），不影響其他項目。
排定的 WebView2 刪除失敗時保留排定與原因，設定頁顯示原因，下次啟動再試一次；結果也寫入 GUI 診斷紀錄（`webview-cache-cleared`／`webview-cache-clear-failed`）。


工作區的 `workspace.json` 記錄格式值。1.0 新建的工作區寫入 `instanceharbor-workspace-1`。
rc2 與開發版建立的工作區保留 `instanceharbor-v2-windows-preview-1`；1.0 照常開啟且不改寫，所以舊版仍能開啟它們。
舊版不認得 1.0 新建的工作區，會回報 `UnsupportedWorkspace`。格式值以 `instanceharbor-<用途>-<N>` 命名，只有不相容的變更才增加 `N`。

### 復原金鑰（已移除）

復原金鑰已依 Issue #96 分兩階段移除。1.2.0（第 1 階段）起新啟動的伺服器不再綁定金鑰；
1.3.0（第 2 階段）移除了其餘部分：金鑰建立、輪替、匯出、還原、設定頁的「復原金鑰」分頁、
`ihctl WORKSPACE recovery-key-*`／`recovery-backup-*`／`host-recover` 指令、`scripts/manage-recovery-backup.ps1`，
以及 Host 端的金鑰驗證（`Rebind`、`RecoverChallenge`、`RecoverProof`）。

所有伺服器都使用同一套控制條件：同一個 Windows 帳戶，且執行檔是啟動該伺服器的安裝資料夾中的 GUI 或 `ihctl.exe`。
Manager 重啟後可以直接接手；Host 啟動時即使 run 資料夾裡有 `recovery-pin.json` 也不會讀取。

**舊版綁定金鑰的伺服器**：只有 1.1.0 以前的版本會在啟動時寫入 `runs/<實例>/recovery-pin.json`。
這種 Host 仍在執行時，跑的是舊版程式，仍會拒絕原本 Manager 以外的程序；新版無法改變它的驗證規則，也不再嘗試以金鑰接手。
新版對它送出停止、批次停止或世界指令時一律回報 `HostRestartRequired`（「需要重新啟動」），伺服器本身不受影響。
處理方式：用啟動它的舊版 InstanceHarbor 正常停止（例如保留的便攜版資料夾），或在伺服器主控台輸入 `stop`；
之後用目前的版本重新啟動即可。1.2.0 起 Setup 會等所有伺服器停止才更新，所以實務上只有便攜版跨版本、
不停止伺服器就換版時才會遇到。

**可手動刪除的檔案**：下列檔案不會被自動刪除，目前版本也不再讀取。確認沒有仍在執行、由舊版綁定金鑰的伺服器後可以手動刪除：

| 檔案 | 位置 |
|---|---|
| 金鑰檔 | 工作區根目錄的 `recovery-key.dpapi.json` |
| 金鑰鎖檔 | 工作區根目錄的 `recovery-key.lock`（若存在） |
| 匯出的備份 | 使用者自行選擇的位置，副檔名 `.ihrecovery` |
| 舊 run 的 pin | `runs/<實例>/recovery-pin.json`；伺服器停止後，下次啟動時 run 資料夾會移到 `history/`，之後一併留在那裡 |

回退相容性：回退到 1.2.0 或 1.1.0 時，留在工作區的金鑰檔仍可被那些版本讀取；
目前版本啟動的伺服器沒有 pin，1.2.0 與 1.1.0 的 Manager 都可以用無金鑰的條件控制它們（需是同一個安裝資料夾的執行檔）。

`tests/acceptance/verify-recovery-pin.ps1` 用測試替身（`tests/controlled-server.rs`）驗證：無金鑰工作區啟動的伺服器沒有 pin、
Manager 重啟後可以停止。搭配 `-LegacyBinaryDirectory`（指向 1.1.0 或更早的建置）時另外驗證：舊版建立金鑰檔後，
目前的版本啟動的伺服器仍沒有 pin；舊版綁定金鑰的伺服器回報 `HostRestartRequired` 並繼續執行，用舊版停止後，
目前的版本可以重新啟動並控制它；金鑰檔沒有被自動刪除。
`-Evidence` 必須是新的資料夾。開發版建置只開啟 `InstanceHarbor Dev\workspaces\<名稱>`，所以另以 `-Workspace` 指定新的隔離工作區。

工作區由明確路徑建立。掃描允許與排除名單支援絕對及相對路徑。管理資料夾、匯入與新建可以使用工作區 instances 底下或工作區以外的任意本機資料夾；工作區的內部資料夾、包含工作區的上層資料夾、磁碟根目錄與 UNC 路徑一律拒絕，登記後仍依掃描白名單決定是否納管。測試使用 IPv4 回環監聽。GUI 新建沿用全域 Java 設定，並自動核對需要的 Mojang JAR。1.0 遷移入口已移出正式 GUI；V1 移交指令已移除（#98）。

Windows 一般匯入支援放有已核對 Velocity JAR（任意檔名）與
`velocity.toml` 的代理目錄。預設接受 `127.0.0.1:PORT`。要匯入綁定其他介面的代理，
請在 GUI 的可選欄位輸入與頂層 `bind` 相符的 IPv4 位址。
匯入確認使用同一組位址、Port、核心與設定檔預覽版本。啟動時再次核對登記的位址及 Port。
更新監聽位址後須重新核對匯入。代理可監聽所有介面（`0.0.0.0`），但要輸入 `0.0.0.0` 明確確認；詳細面板會警告代理對區網與外部開放。廣播與群播位址一律拒絕，後端路由仍須是明確位址。

PowerShell 可將 IPv4 附在 `import-preview NAME JAVA DIRECTORY IPV4`。
將預覽回傳的 Port 及 revision 原樣帶入 `import NAME REQUEST JAVA DIRECTORY PORT REVISION IPV4`。
匯入只寫管理登記，Velocity 的路由、轉送與玩家登入設定由伺服器資料夾提供。
正常停止時 Host 對 Velocity 送出 `shutdown`，對遊戲後端送出 `stop`。

伺服器停止時會先關閉 port，再結束 Java，最後 Host 才退出，所以只依程序與監聽者推算的狀態會短暫經過「啟動中」與「工作階段未定」。只要有停止要求，GUI 一律顯示「停止中」，直到確認已停止。停止要求包括：GUI 送出的單台停止、批次停止，以及 run 資料夾中的 `stop-queued`、`stop-sent` 與 `console-stop-typed`；最後一個標記會以 `stopPhase: "Typed"` 回報。port 被其他程序占用時仍顯示「Port 被占用」。
此次範圍為一般匯入與啟停，代理 Port 和路由由 `velocity.toml` 管理。

Vue 與 CLI 共用 Rust 管理入口，批次啟動、正常停止及重啟由工作區的常駐 Manager 保存。
關窗後可在操作紀錄查回原工作，行為與隔離驗證見批次生命週期。

操作失敗只顯示在失敗對話框，不寫進實例清單上方的狀態文字。從本視窗送出的批次中，每台失敗或無法核對的實例一出現就列進同一個對話框，其他實例繼續排隊與啟動；對話框開著時後續失敗會併入，清單過長時在對話框內捲動。批次啟動建立時先檢查每台登記的 Java 檔案是否存在，找不到的實例立即記為失敗，不等前面的實例就緒。批次紀錄只保存穩定代碼：`JavaExecutableMissing`、`JavaExecutableUnreadable`、`PortOccupied` 與 `StartIntentChanged` 原樣保留，其他啟動錯誤記為 `StartRejected`，不保存原始系統訊息。
Host 的控制管線限制同 Windows 帳戶及本候選執行檔。強制停止須由使用者明確確認。


### 啟動中停止與逾時後重試

Host 收到停止要求後先排隊，等 Paper 的啟動日誌出現 Done 才送出 stop。觀察資料分開標示已排隊和已送出。管理端的停止等待逾時後，原工作紀錄保留結果未確認。GUI 可對仍是同一個 run 的程序提出新的正常停止，CLI 則用新請求 ID 與原 run ID。已確認停止時，重新啟動會直接啟動；啟動中或正在監聽時，會先正常停止。重啟等待停止時逾時就結束這次重啟工作，後續不會自動啟動新 run。

啟動在啟動前檢查（preflight，指尚未改動 run 資料夾、也尚未啟動 Host 或 Java 的階段）失敗時，管理端移除這次預留的工作紀錄，同一請求 ID 可以直接重送，不會變成 `ResultUnconfirmed`。已開始建立 run 之後的失敗，以及重啟中已完成停止的失敗，仍保留結果未確認。登記的 Java 執行檔不存在時回報 `JavaExecutableMissing`，無法讀取時回報 `JavaExecutableUnreadable`；GUI 會請使用者到「實例設定」→「Java 與 JVM」重新選擇 Java。

隔離驗證會縮短管理端的等待期限，重現 Paper 尚未到 Done 時發生 StopTimeout。這個測試設定只適用 Debug 驗證器及其 .evidence 工作區。它不會加速或變更 Java 的停止行為。驗收時可在狀態為啟動中時按正常停止，確認先看到等待提示，隨後回到已停止。不要對既有測服施加負載。


### 緊急停止

正常停止送出後，同一位置顯示紅字「緊急停止」。取消確認或按 Esc 會返回原畫面，讓原本的正常停止繼續。確認視窗的預設焦點是「取消」，紅色「強制停止」會再次核對實例的 run。Host 只終止自己持有的 Java 子程序；原工作階段若已退出，直接回報退出。強制停止可能遺失未存檔的世界變更，完成後須確認 Host 和 Java 退出且連接埠已釋放。強制退出不符合正常重啟的啟動條件。

隔離驗證會暫停自己建立的 Paper Java 程序，讓正常停止保持等待，以便確認焦點、取消、深淺色及強制停止。驗收時可在隔離 Paper 啟動中按「正常停止」，再點「緊急停止」，先取消一次，再重新確認。若 Paper 在確認前已正常停止，應回到已停止。


## 伺服器後台

### 伺服器後台（預設開啟）

所有伺服器核心每次啟動都使用後台，包括 Spigot、Paper、Folia、Purpur 等 Paper 分支與 Velocity，不再依核心家族限制，也不需要工作區開關檔（舊的 `native-console.enabled` 已無作用）。後台把按鍵交給伺服器的標準輸入，不論核心用 JLine 編輯指令列或一般逐行讀取都適用。
Host 在啟動時依序選擇，並把結果與跳過原因寫入 `runs/<實例>/console-tier.json`；實例詳情的「後台」欄顯示本次使用哪一層及原因。

1. **InstanceHarbor 後台（tier 1）**：執行檔旁、雜湊固定的 `conpty.dll` 與 `OpenConsole.exe`，在 InstanceHarbor 自己的後台視窗顯示。
   優先使用，可避開 Windows Terminal 的顯示問題。
2. **Windows 內建主控台元件（tier 2）**：tier 1 檔案缺少、雜湊不符或建立失敗時，改用 Windows 內建的 pseudoconsole（kernel32 `CreatePseudoConsole`），仍在 InstanceHarbor 後台視窗顯示。
3. **獨立主控台視窗（tier 3）**：只有 tier 1、2 都不可用，且使用者在 GUI 的警告對話框選「以主控台視窗啟動」時才使用。
   Windows 依預設終端機設定開啟 conhost 或 Windows Terminal。**關閉該視窗會立即停止伺服器。**
   Host 以主控台輸入事件送出 stop 與世界設定指令；輸出由 `logs/latest.log` 複製到 `stdout.log`。
   批次啟動、自動重啟與 `restart` 永不進入 tier 3。
4. **一般模式（plain）**：沒有後台。只有 Java／伺服器目錄／核心路徑 260 個 UTF-16 字元以上，或 tier 1、2 都無法建立且使用者未確認 tier 3 時使用。

舊版 Java 由核心 JAR 的相對檔名（預設 `server.jar`）啟動，避開絕對路徑造成的 ZipFS 問題。

**手動輸入與世界設定指令並存**：Host 追蹤使用者在後台正在編輯的那一行。受管指令（世界規則、遊戲規則）只在該行為空時送出；
使用者有未送出的輸入時，指令等到使用者按 Enter 或到期限為止。到期仍未送出時回報 `WorldConsoleInputBusy`（未寫入，可重試）。
在「世界設定」儲存的遊戲規則若因此未送出，狀態為「後台那一行輸入完成後即時套用」：Host 在同一次執行中每 2 秒重試，該行清空後立即套用並讀回；停止前仍未送出時，下次啟動就緒後套用。

**停止後寫入存檔**：遊戲規則到停止前都沒有送出時，InstanceHarbor 在確認正常停止後，直接把它寫進世界存檔，
世界設定頁顯示「已寫入世界存檔，下次啟動時核對」。條件與步驟：

- 只在「InstanceHarbor 送出停止指令、Java 以代碼 0 結束」並取得世界的執行期租約後寫入。由 GUI 或 CLI 停止、Manager 背景掃描，
  或下次啟動前的檢查執行，伺服器執行中不碰存檔。遊戲內 `/stop`、當機或強制停止不寫入，維持下次啟動套用。
- 只寫主世界，與後台 `gamerule` 指令及讀回核對的範圍一致：26.x 為 `dimensions/minecraft/overworld/data/minecraft/game_rules.dat`
  （Spigot 為 `data/minecraft/game_rules.dat`），舊版為 `level.dat` 的 `Data/GameRules`。
- 只替換規則值本身，規則必須已經以該版本的型別存在。寫入前把原檔複製到工作區
  `history/world-save-backups-<實例>/`（保留最近 20 份），以暫存檔原子替換後重新讀回；讀回不符就還原原檔。
- 無法寫入時原檔不變，畫面說明原因，規則改回下次啟動套用。下次啟動就緒後仍以後台讀回核對；存檔已是目標值時只讀回、不重送。
- 世界時間不在此範圍，維持下次啟動套用。
方向鍵、Tab 補全等無法讀回的編輯會讓該行維持「非空」直到按 Enter。

**tier 1 runtime 來源**：`packaging/console-runtime.json` 固定 Microsoft ConPTY NuGet `1.25.260930003` 的簽署者，以及 `architectures.x64` 與 `architectures.arm64` 各自的檔案雜湊、套件內路徑與 PE Machine（#66），
`native_console.rs`（依建置架構選用其中一組）、`packaging/pack-windows.ps1`、`packaging/install-windows.ps1` 的雜湊由測試核對一致。
`packaging/provision-console-runtime.ps1 -Source <資料夾或本機 .nupkg> -Destination <執行檔資料夾> [-Architecture x64|arm64]` 核對 SHA-256、該架構的 PE Machine 與 Microsoft Authenticode 簽章後複製，不下載任何檔案；
目的地已有不同內容的同名檔時拒絕覆寫。`packaging/build-product.ps1` 以 `-ConsoleRuntimeSource` 呼叫它；開發版缺少來源時只警告（改用 tier 2），`-Release` 會失敗。

**測試各層**：開發版 Host 讀取環境變數 `IH_CONSOLE_TIER_LIMIT=system|window|plain`，跳過較高的層（原因 `ConsoleTierLimited`）。正式版忽略此變數。
`ihctl WORKSPACE console-plan <實例>` 回傳下次啟動預計的層、跳過原因與是否需要確認。
開發版另有 `ihctl WORKSPACE console-io <實例> <run> input <JSON 字串>`（或 `read <offset>`），經與後台視窗相同的 Named Pipe 送出輸入，用於不開 GUI 的自動驗證；正式版沒有此指令。

**日誌**：「查看啟動紀錄」對話框把 pseudoconsole 寫入的 VT 控制碼轉成純文字行；`stdout.log` 原檔不變。
伺服器啟動中或監聽中時，對話框每 2 秒在背景重讀；內容沒變不重繪。捲到底部時會跟著新輸出，往上捲時保留位置。背景讀取失敗時保留最後內容。

### Windows 原生後台視窗

主程式首次建立視窗時置中。重複執行只聚焦已開啟的主視窗，保留其位置。

後台使用 Windows 原生標題列與邊框。可拖邊框調整視窗、最大化，或從最大化狀態拖曳標題列還原。
視窗標題與分頁、貼上對話框文字跟隨介面語言。終端在可用空間變動時核對目前輸出，讀到尾端後向同一次執行的 ConPTY 送出尺寸。連續拖曳時合併中間尺寸，沒有輸出需要解析的過時尺寸不觸發重排。已有輸出的資料仍按 Host 回報的格線解析。
捲動使用貼近終端視窗右緣的細版懸浮捲軸，保留滾輪、鍵盤及拖曳操作。終端內層的原生捲軸隱藏，懸浮捲軸顯示時不改變文字寬度。手動捲過即時輸出底部時，最多將最後有內容的一行移到視窗頂端。留白只存在畫面上，開始輸入時回到即時提示列。隱藏後台時該次終端仍持續接收輸出。
尺寸同步需要當次 Host 支援。舊 Host 維持本來的終端尺寸，視窗操作仍由 Windows 處理。

後台有選取文字時，可用 Ctrl+C、Ctrl+Shift+C 或 Ctrl+Insert 複製。未選取文字時，Ctrl+C 在後台攔下。貼上支援 Ctrl+V、Ctrl+Shift+V 和 Shift+Insert。單行貼上只帶入文字。含換行時先顯示確認，焦點預設在「仍要貼上」，按 Esc 可取消。
