# Havaii Cavalo Gay Taskbar (v2.0 Universal)

Aplicativo nativo em Rust/Win32 (sem dependências externas, ~530 KB) que exibe a bateria dos seus periféricos sem fio diretamente no **canto direito da barra de tarefas do Windows 10/11** — com ícones vetoriais de **Mouse**, **Teclado**, **Headset** e **Controle** ao lado da porcentagem restante.

Agora com **detecção dinâmica universal** para **+500 modelos de periféricos sem fio** e **instalador oficial em `.exe`**!

---

## Como Instalar

### Opção 1 — Instalador Oficial *(Recomendado)*
1. Baixe e execute **`Havaii Cavalo Gay Taskbar Setup.exe`** (disponível em **Releases**).
2. Escolha a **pasta de instalação** clicando em **Alterar...** (padrão: `%LOCALAPPDATA%\Havaii Cavalo Gay Taskbar`), marque as opções desejadas (inicialização automática com o Windows, atalho no Menu Iniciar e Área de Trabalho) e clique em **Instalar Agora**.
3. O instalador copia o programa para o diretório escolhido, registra a inicialização automática no Windows, cria os atalhos e adiciona o desinstalador em *Configurações → Aplicativos*.

### Opção 2 — Executável Portátil
1. Baixe e execute **`Havaii Cavalo Gay Taskbar.exe`** de qualquer pasta.
2. Na primeira execução ele cria o `config.json`, registra a inicialização automática e aparece ao lado do relógio.

---

## Periféricos Compatíveis (+500 modelos + Bluetooth Universal)

O programa detecta automaticamente os periféricos conectados (sem precisar configurar manualmente) usando **5 camadas de leitura segura (somente leitura)**:

1. **Drivers HID 2.4GHz / USB dedicados (50+ marcas):**
   - **Logitech:** Todos os mouses e teclados HID++ 1.0 e 2.0 (G Pro X Superlight 1/2/Dex, G502 X, G305, G903, MX Master 3/3S, MX Keys, G915, receptores Unifying, Bolt e Lightspeed multi-dispositivo); headsets G533, G535, G633, G733, G735, G933, G935, G PRO, G PRO X 2, G325, Astro A30 e Astro A50 Gen 4/5.
   - **Razer:** 79 mouses e teclados (Viper V2/V3/V4 Pro, DeathAdder V2/V3/V4 Pro, Basilisk V3/V4 Pro, Naga Pro/V2/V3, Orochi V2, Cobra Pro, BlackWidow V3/V4, DeathStalker V2, Joro); headsets Barracuda X (2021/2022/Chroma), BlackShark V2/V3/V3 Pro/V3 X, Kraken V4/V4 Pro e Nari.
   - **SteelSeries:** Headsets Arctis 1/7/7+/9, Nova 3P/5/7, Nova Pro Wireless/Omni, Nova Elite, GameBuds; teclados Apex Pro TKL/Mini Wireless; mouses Aerox 3/5/9/Gen 2, Prime, Rival 3/650/Pro.
   - **HyperX:** Headsets Cloud Alpha, Alpha 2, Flight, Flight S, Core, Cloud II / II Core, Cloud III / III S, Stinger 2; mouses Pulsefire Haste 2 e Dart.
   - **Corsair:** Headsets Void, Void v2, HS80 RGB/MAX, Virtuoso SE/XT/MAX; receptores Slipstream, K65 PLUS Wireless, SABRE v3 PRO, NIGHTSWORD v2 e mouses/teclados sem fio via cabo.
   - **ASUS ROG & TUF:** 19+ mouses (Gladius III, Harpe Ace/Mini/Extreme/II, Keris II, Chakram X, Spatha X, TUF M4, ROG OMNI); teclados Claymore II, Azoth/X/Extreme, Strix Scope II/RX, Falchion; headsets Strix Go 2.4, Delta II, Pelta, Cetra SpeedNova e TUF H3.
   - **Attack Shark / LAMZU / Glorious / WLmouse / MCHOSE / VXE / ATK / VGN / Pulsar / Redragon / AULA / AJAZZ / Keychron / NuPhy / Lofree / Akko / Wobkey / CHERRY / Rapoo / Darmoshark / Delux / Ninjutso / VAXEE / Waizowl / Cooler Master / MSI / NZXT / G-Wolves / Endgame Gear / Alienware / Bloody / BY Tech / ELECOM / HATOR / MonsGeek / Trust / Zebronics** (incluindo Attack Shark R5 Ultra, X3/X6/X11/R1/V3 Pro, Redragon M690/M719/M901/M913/Azure K652/H510-PRO, AULA F75/F87/F99/F108, AJAZZ AK820/AJ159/AJ179/AJ200, VXE R1, MCHOSE A5/A7/G3/G75/K87/V9/X9, etc.).
   - **Controles:** PlayStation DualSense, DualSense Edge, DualShock 4 (USB e Bluetooth), Nintendo Switch Pro Controller e Joy-Con (L/R), **Xbox 360 / One / Series X|S (XInput)**, **Flydigi** (Direwolf 1–4, Vader 2–5 Pro, Apex 2–6 via Native, DInput, XInput + SpaceStationService e Bluetooth), 8BitDo Ultimate 2/3, GameSir Nova 2 Lite, Steam Controller (2015/2026), NVIDIA SHIELD, Amazon Luna e SInput.
   - **Headsets & Áudio Profissional:** Sony PULSE 3D / Gold / Platinum, Sony INZONE Buds / H5 / H9 II, Audeze Maxwell / Maxwell 2, Skullcandy PLYR / Crusher PLYR 720, JBL Quantum 350/360X/810/910, Jabra Link 380/390/Evolve2/Evolve3, Poly BT600 (Voyager), EPOS BTD 800, Lenovo VoIP, FIFINE HT6 e HECATE G5 Max.
2. **Bluetooth Classic (HFP) & Bluetooth LE (BLE GATT `0x180F` / `0x2A19`) Universal:**
   - Funciona automaticamente com praticamente qualquer fone/headset (AirPods, Galaxy Buds, QCY, JBL, Sony WH/WF, Edifier, Redragon H510-PRO, Logitech G435), teclado (Redragon Azure K652 `BT 5.0KB`, Keychron, Royal Kludge, MX Keys, Apple Magic), mouse ou controle pareado por Bluetooth no Windows — filtrando dispositivos BLE desconectados em cache!
3. **USB-IF HID Battery Strength (`0x0006:0x0020`) Padrão:**
   - Lê automaticamente qualquer periférico sem fio compatível com o padrão oficial HID Battery Strength (sem precisar de driver específico).

> **Nota sobre Redragon K652GG-RGB-PRO e H510-PRO no dongle 2.4GHz:** o firmware dos receptores 2.4GHz desses dois modelos não envia telemetria de bateria ao PC; enquanto estiverem no dongle, o app exibe `2.4G` (ou `USB` no cabo) e, ao alternar para **Bluetooth**, passa automaticamente a exibir a porcentagem exata (**0–100%**).

---

## Controles e Atalhos

- **Clique Esquerdo** na barra (ou ícone da bandeja): abre o **painel flutuante** dinâmico com cards detalhados, barras de bateria e botões **Atualizar agora** / **Diagnóstico**.
- **Clique Direito** na barra (ou ícone da bandeja):
  - **Barra na Taskbar (ao lado do relógio)** *(padrão)*
  - **Ícones Individuais na Bandeja (System Tray)**
  - **Barra + Ícones Individuais na Bandeja**
  - **Mostrar periféricos desconectados**
  - **Mover barra** (ou segure **`Shift` + arraste** horizontalmente com o mouse!)
  - **Iniciar junto com o Windows**
  - **Abrir diagnóstico dos periféricos** (`diagnostico_bateria.txt`)
- **Linha de comando:**
  - `"Havaii Cavalo Gay Taskbar.exe" --diagnose`
  - `"Havaii Cavalo Gay Taskbar Setup.exe" --uninstall` (desinstala e limpa registro/atalhos)

---

## Como Recompilar (desenvolvedores)

```powershell
# 1. Compilar o aplicativo principal (release)
cargo build --release --bin havaii_cavalo_gay_taskbar

# 2. Compilar o instalador (embute automaticamente o .exe acima + assets/creator.jpg)
cargo build --release --bin havaii_cavalo_gay_installer

# 3. Copiar os binários finais
Copy-Item "target\release\havaii_cavalo_gay_taskbar.exe" "Havaii Cavalo Gay Taskbar.exe" -Force
Copy-Item "target\release\havaii_cavalo_gay_installer.exe" "Havaii Cavalo Gay Taskbar Setup.exe" -Force
```
