# InstanceHarbor 1.3.0

系統需求與 [1.0.0](windows-1.0.0.md) 相同。和 1.2.0 一樣提供 Windows x64 與 Windows ARM64 的 Setup 與便攜版 ZIP，檔名分別帶 `windows-x64` 與 `windows-arm64`。ZIP 請完整解壓後執行 InstanceHarbor.exe。Setup 尚未簽章。

這一版以精簡為主：移除復原金鑰與幾項很少用到的功能，並重新整理設定頁。

## 移除

- **復原金鑰**（[#96](https://github.com/Command1264/InstanceHarbor/issues/96) 第 2 階段）：
  - 移除「復原金鑰」分頁、`ihctl` 的 `recovery-key-*`／`recovery-backup-*`／`host-recover` 指令，以及 `scripts/manage-recovery-backup.ps1`。
  - 所有伺服器在 Manager 重啟後都可以直接接手，條件是同一個 Windows 帳戶，且由同一個安裝資料夾的 GUI 或 `ihctl.exe` 操作。
  - 工作區的 `recovery-key.dpapi.json` 與匯出的 `.ihrecovery` 備份不會被自動刪除，確認不再需要後可以手動刪除。
- **每台實例的後台標題**：實例設定的「後台」分頁已移除，後台視窗一律使用「語言與外觀」裡的全域標題範本。
  - 先前為個別實例設定的標題仍保留在 `preferences.json`，回退到 1.2.0 時照常生效。
- **沒有使用者的 `ihctl` 指令**：`admin-install`、`admin-verify`、`compatibility-probe-check`、`world-batch-preview`、`presentation-metadata`、`create-download`，以及 V1 交接用的 `v1-handoff`、`v1-handoff-preview`、`v1-handoff-rollback`、`legacy-preview`。

## 設定頁調整

- 「應用程式設定」維持 9 個分頁：
  - 「核心更新」改名為「伺服器核心」，放在「建立實例」之後。勾選框改為「預先下載 Minecraft 伺服器核心更新」，並說明它只下載 Paper、Purpur、Velocity 的核心 JAR，不會更新 InstanceHarbor 本身。
  - 「應用程式更新」併入「關於」，改名為「關於與更新」，放在最後。更新通道與自動檢查在分頁下方的「更新設定」。
- 很少修改的設定收進各分頁底部的「進階」折疊區；值不是預設時會自動展開：
  - 應用程式設定「語言與外觀」的 Windows 路徑分隔符。
  - 實例設定「停止與重啟」的重啟緩衝。
  - 實例設定「自動重啟」的進階重試策略與相關數值。
- 「測試管理員」的 LuckPerms 權限節點與群組，收進授權選項下方的「權限節點與群組」折疊區；選「自訂權限節點」時自動展開。
- 選中的設定分頁改為和側欄一致的樣式，比較容易看出目前所在的分頁。

## 修正與改善

- 捲動設定內容時，只有內容區域捲動，頁面標題與分頁列固定不動。
- 切換主選單頁面、設定分頁、設定對象或伺服器時，畫面回到頂端，不再停在上一個畫面的捲動位置。
- 設定、建立實例、實例清單、核心維護、記錄與側欄在資料讀回前就先排好版面，以停用狀態或 `--` 佔位，開啟時畫面不再跳動。

## 從 1.2.0 升級

1. 正常停止所有伺服器。
2. 執行 1.3.0 Setup（x64 電腦用 `windows-x64`，ARM64 電腦用 `windows-arm64`），或在「關於與更新」用應用程式內更新。更新會沿用原本的安裝範圍與資料夾。
3. Setup 會關閉 1.2.0 的 GUI 與 Manager；有伺服器執行時 Setup 會等待，不替妳停止伺服器。

**由 1.1.0 以前版本啟動、仍在執行的伺服器**：這些伺服器綁定了復原金鑰，1.3.0 無法控制它們，停止或送出世界指令時會顯示「需要重新啟動」，伺服器本身不受影響。請用啟動它的舊版正常停止，或在伺服器主控台輸入 `stop`，再用 1.3.0 啟動。依上面的步驟先停止伺服器再升級，就不會遇到這種情況。

## 回退到 1.2.0

- 1.3.0 沒有新增偏好設定欄位，1.2.0 可以照常讀取工作區與 `preferences.json`。
- 回退前請備份工作區，並正常停止伺服器、結束 GUI 與 Manager。

此公開版本使用合成路由資料。預設不替任何身分授予權限；請由使用者自行管理伺服器權限。
