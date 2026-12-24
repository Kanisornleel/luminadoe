# LuminaDOE — Windows Native Build Guide / คู่มือการบิลด์โปรแกรมบน Windows

Build **LuminaDOE** into a lightweight (~5 MB), offline-first native Windows 10/11 desktop application (NSIS `.exe` installer, WiX `.msi` installer, and standalone portable `luminadoe.exe`) powered by **Rust + Tauri v2 + WebView2** — **with zero Node.js or JavaScript bundler required**.

คู่มือการคอมไพล์และสร้างไฟล์ติดตั้ง **LuminaDOE** สำหรับ Windows 10/11 แบบ Native (ทั้งไฟล์ติดตั้ง `.exe` แบบ NSIS, `.msi` แบบ WiX และไฟล์พกพา `luminadoe.exe`) ด้วย **Rust + Tauri v2 + WebView2** โดย **ไม่ต้องติดตั้ง Node.js หรือเครื่องมือ Bundle ฝั่ง JavaScript**

---

## Architecture Overview / ภาพรวมสถาปัตยกรรม

- **Root Rust Workspace (`Cargo.toml`):** Contains only `crates/doe_core` and `crates/doe_bridge` (100% pure Rust `std`, zero external crates). Running `cargo test --workspace` works completely offline on Linux, macOS, and Windows.
- **Standalone Tauri v2 Crate (`src-tauri/Cargo.toml`):** Declares its own `[workspace]` root so it stays decoupled from root offline tests, while directly linking `doe_core` and `doe_bridge` via local paths and embedding `ui/` (`frontendDist: "../ui"`).
- **100% Engine & IPC Parity:** Every command in `docs/API_CONTRACT.md` executes through `doe_bridge::api::dispatch_command` inside `src-tauri/src/lib.rs` (via both `doe_invoke` and all 23 named Tauri commands), with `health` reporting `"mode": "tauri"`.

- **เวิร์กสเปซหลัก (`Cargo.toml`):** ประกอบด้วย `crates/doe_core` และ `crates/doe_bridge` (Pure Rust 100% ไม่มีไลบรารีภายนอก) ทำให้รัน `cargo test --workspace` แบบออฟไลน์ได้ทันที
- **โปรเจกต์ Tauri v2 แบบแยกส่วน (`src-tauri/Cargo.toml`):** กำหนด `[workspace]` แยกไว้เพื่อไม่รบกวนการทดสอบแบบออฟไลน์ แต่ดึงเอนจิน `doe_core` และ `doe_bridge` มาใช้งานโดยตรง พร้อมฝังหน้า UI จากโฟลเดอร์ `ui/` เข้าไปในไฟล์ `.exe` โดยไม่ต้องใช้ npm/Vite

---

## Option 1: Build Locally on Windows 10/11 / วิธีที่ 1: บิลด์บนเครื่อง Windows 10/11 โดยตรง

### 1. Prerequisites / โปรแกรมที่ต้องติดตั้งล่วงหน้า

| Requirement / สิ่งที่ต้องใช้ | Notes / รายละเอียด | Quick Install (PowerShell) |
|---|---|---|
| **Windows 10 (1809+) or Windows 11 (x64)** | WebView2 Runtime is preinstalled on Windows 11 | Built-in / [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) |
| **Rust (MSVC toolchain)** | Rust 1.77.2+ (`x86_64-pc-windows-msvc`) | `winget install Rustlang.Rustup` |
| **Visual Studio C++ Build Tools** | Select *"Desktop development with C++"* workload | `winget install Microsoft.VisualStudio.2022.BuildTools` |
| **Tauri CLI v2** | Auto-installed by `build-windows.ps1` if missing | `cargo install tauri-cli --version "^2" --locked` |

> **Tip / เคล็ดลับ:** After installing Rust or Visual Studio Build Tools, close and reopen PowerShell so `cargo`, `rustc`, and `link.exe` appear in `PATH`. (หลังติดตั้ง Rust หรือ C++ Build Tools ให้ปิดและเปิด PowerShell ใหม่ก่อนรันคำสั่งบิลด์)

### 2. One-Command Build Script / สั่งบิลด์อัตโนมัติด้วยคำสั่งเดียว

Open **PowerShell** in the `luminadoe` repository root and run:
เปิด **PowerShell** ที่โฟลเดอร์หลักของโปรเจกต์ `luminadoe` แล้วรัน:

```powershell
# Build both NSIS (.exe) and WiX (.msi) release installers + run all Rust tests
# บิลด์ทั้งไฟล์ติดตั้ง .exe (NSIS) และ .msi (WiX) พร้อมรันเทสต์เอนจินสถิติทั้งหมด
.\scripts\build-windows.ps1
```

If PowerShell blocks unsigned local scripts, run once with process-scoped bypass:
หาก PowerShell แจ้งเตือนเรื่อง ExecutionPolicy ให้ใช้คำสั่งนี้แทน:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1
```

#### Useful Script Options / ตัวเลือกเพิ่มเติมของสคริปต์

```powershell
# Build only the NSIS setup installer (.exe) — fastest installer build
.\scripts\build-windows.ps1 -Target nsis

# Build only the WiX enterprise installer (.msi)
.\scripts\build-windows.ps1 -Target msi

# Build only the standalone portable executable (luminadoe.exe, no installer)
.\scripts\build-windows.ps1 -Target portable

# Skip `cargo test --workspace` during iterative UI rebuilds
.\scripts\build-windows.ps1 -SkipTests

# Force regenerating .ico / .png icons after editing src-tauri/icons/icon.svg
.\scripts\build-windows.ps1 -RegenerateIcons
```

### 3. Manual Tauri CLI Commands / คำสั่ง Tauri CLI แบบกำหนดเอง

```powershell
# 1) Run pure-Rust statistical engine tests (from repo root)
cargo test --workspace

# 2) Enter src-tauri directory
cd src-tauri

# 3) Regenerate Windows icons from SVG (optional, already included)
cargo tauri icon icons/icon.svg

# 4) Launch live desktop development window (instant WebView2 preview)
cargo tauri dev

# 5) Build release NSIS (.exe) + WiX (.msi) installers
cargo tauri build
```

---

## Option 2: Automatic Cloud Build via GitHub Actions / วิธีที่ 2: บิลด์อัตโนมัติบนคลาวด์ผ่าน GitHub Actions (ไม่ต้องมีเครื่อง Windows)

This repository includes [`.github/workflows/build-windows.yml`](.github/workflows/build-windows.yml), which compiles and packages native Windows x64 installers automatically on GitHub's `windows-latest` runners.

โปรเจกต์มีไฟล์ [`.github/workflows/build-windows.yml`](.github/workflows/build-windows.yml) พร้อมใช้งาน คุณสามารถสั่งสร้างไฟล์ `.exe` และ `.msi` บนเซิร์ฟเวอร์ Windows ของ GitHub ได้ฟรีโดยไม่ต้องติดตั้งเครื่องมือบนเครื่องตัวเอง:

### Step-by-Step / ขั้นตอนการใช้งาน

1. **Push** this repository to GitHub (to `main` or `master`).
   อัปโหลดโค้ดขึ้น GitHub (`main` หรือ `master`)
2. Open your repository on GitHub → click the **Actions** tab → select **Build Windows Desktop (Tauri v2)**.
   เปิดหน้า Repository บน GitHub → กดแท็บ **Actions** → เลือกเวิร์กโฟลว์ **Build Windows Desktop (Tauri v2)**
3. Click **Run workflow** (choose `nsis,msi`, `nsis`, or `msi`) — or simply push a commit to `main`.
   กดปุ่ม **Run workflow** (เลือก `nsis,msi`, `nsis`, หรือ `msi`) หรือรอให้ทำงานอัตโนมัติเมื่อ push โค้ด
4. Once the green checkmark appears, scroll down to **Artifacts** and download **`luminadoe-windows-x64-installers`**.
   เมื่อบิลด์เสร็จ (เครื่องหมายถูกสีเขียว) ให้เลื่อนลงไปที่ส่วน **Artifacts** แล้วดาวน์โหลดไฟล์ **`luminadoe-windows-x64-installers`**

### Creating a Tagged GitHub Release / การสร้าง Release พร้อมไฟล์ดาวน์โหลดอัตโนมัติ

Push a semantic version tag starting with `v` to automatically publish a GitHub Release with attached `.exe`, `.msi`, `luminadoe.exe`, and `SHA256SUMS.txt`:

```bash
git tag v0.1.0
git push origin v0.1.0
```

---

## Output Artifacts & File Associations / ไฟล์ผลลัพธ์และการผูกนามสกุลไฟล์

After a release build completes, artifacts are located under `src-tauri/target/release/`:

| Artifact / ไฟล์ผลลัพธ์ | Path / ตำแหน่งไฟล์ | Best For / เหมาะสำหรับ |
|---|---|---|
| **NSIS Setup Installer** | `src-tauri/target/release/bundle/nsis/LuminaDOE_0.1.0_x64-setup.exe` | End users (no Admin/UAC needed, installs per-user into `%LOCALAPPDATA%\LuminaDOE`) / ผู้ใช้ทั่วไป (ไม่ต้องใช้สิทธิ์ Admin) |
| **WiX Enterprise Installer** | `src-tauri/target/release/bundle/msi/LuminaDOE_0.1.0_x64_en-US.msi` | Lab PCs & IT deployment (Group Policy / SCCM / Intune) / ห้องแล็บและฝ่ายไอทีองค์กร |
| **Portable Binary** | `src-tauri/target/release/luminadoe.exe` | Quick testing or USB portable use (requires WebView2 Runtime on host) / รันทันทีไม่ต้องติดตั้ง |

### Registered Windows File Associations / นามสกุลไฟล์ที่ลงทะเบียนกับ Windows

Installing via `.exe` or `.msi` automatically registers:
- **`.doex`** — *LuminaDOE Project* (`application/vnd.luminadoe.project+json`, primary handler)
- **`.dxpx`** — *Design-Expert Project* (`application/vnd.statease.dxpx+xml`, alternate viewer)

Double-clicking a `.doex` or `.dxpx` file launches LuminaDOE and exposes the file contents safely to the UI via the `take_launch_file` Tauri command.

---

## IPC Contract Verification / การตรวจสอบระบบเชื่อมต่อ IPC

LuminaDOE's desktop runtime (`src-tauri/src/lib.rs`) supports **both** calling conventions defined in `docs/API_CONTRACT.md`:

1. **Universal dispatcher:**
   ```js
   const jsonStr = await window.__TAURI__.core.invoke("doe_invoke", {
     cmd: "analyze_anova",
     payloadJson: JSON.stringify(request),
   });
   ```
2. **Direct named commands (all 23 commands from `API_CONTRACT.md`):**
   ```js
   const jsonStr = await window.__TAURI__.core.invoke("analyze_anova", {
     payloadJson: JSON.stringify(request),
   });
   ```

Calling `health` returns `{"ok":true,"data":{"engine":"LuminaDOE doe_core","version":"0.1.0","mode":"tauri"}}`.

---

## Troubleshooting / การแก้ไขปัญหาที่พบบ่อย

### 1. `linker 'link.exe' not found`
- **Cause / สาเหตุ:** Visual Studio C++ Build Tools are not installed or missing the MSVC x64 component.
- **Fix / วิธีแก้:** Run Visual Studio Installer → Modify **Build Tools 2022** → check **Desktop development with C++** (MSVC v143 + Windows 10/11 SDK) → restart PowerShell.

### 2. Windows SmartScreen ("Windows protected your PC")
- **Cause / สาเหตุ:** Self-built installers are unsigned unless you configure an Authenticode code-signing certificate (`TAURI_SIGNING_PRIVATE_KEY` or Windows certificate thumbprint in `bundle.windows.certificateThumbprint`).
- **Fix / วิธีแก้:** For personal/lab builds, click **More info → Run anyway** (คลิก **ข้อมูลเพิ่มเติม → เรียกใช้ต่อไป**). For public enterprise distribution, sign the binary with an EV or Azure Trusted Signing certificate.

### 3. Missing WebView2 on older Windows 10 machines
- **Cause / สาเหตุ:** Older Windows 10 builds (prior to 21H2) may not include Edge WebView2 Runtime by default.
- **Fix / วิธีแก้:** The NSIS and MSI installers are configured with `webviewInstallMode: downloadBootstrapper (silent: true)` and will install WebView2 automatically when online. For strictly offline labs, preinstall the official [WebView2 Evergreen Standalone Installer](https://developer.microsoft.com/microsoft-edge/webview2/).

### 4. Rebuilding Icons After Editing `icon.svg`
- Run `.\scripts\build-windows.ps1 -RegenerateIcons` (or `cargo tauri icon icons/icon.svg` inside `src-tauri/`).
