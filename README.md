# Havaii Cavalo Gay Taskbar

Aplicativo nativo em Rust/Win32 (`.exe` único, sem dependências externas) que exibe a bateria dos seus periféricos diretamente no **canto direito da barra de tarefas do Windows** — com um pequeno ícone vetorial de **Mouse**, **Teclado**, **Headset** e **Controle** ao lado da porcentagem restante.

## Periféricos Suportados

| Ícone | Periférico | Como lê a bateria |
| :--- | :--- | :--- |
| **Mouse** | **Attack Shark R5 Ultra** | **USB-C (`373E:0046`) e Dongle 2.4GHz (`373E:0047`)**: leitura direta de **0–100%** + status de carregamento via protocolo HID proprietário (e fallback via Bluetooth). |
| **Teclado** | **Redragon Azure K652GG-RGB-PRO** | **Bluetooth (`BT 5.0KB` / `BT 3.0KB`)**: leitura exata de **0–100%** ao vivo via BLE GATT (`0x180F` / `0x2A19`) e Windows PnP, voltando automaticamente para `2.4G` quando desconectado do Bluetooth.<br>**USB-C (`258A:0049`)**: detecta conectado/carregando (`USB`).<br>**Dongle 2.4GHz (`25A7:FA70`)**: detecta conectado (`2.4G`). *Nota de hardware: o firmware do receptor Compx `25A7:FA70` não transmite porcentagem de bateria ao PC (nem o software oficial da Redragon lê); alterne para Bluetooth para exibir a % exata ou pressione `Fn + Shift Dir` no teclado.* |
| **Headset** | **Redragon H510-PRO (Zeus Pro)** | **Bluetooth**: leitura exata de **0–100%** nativa do Windows.<br>**USB-C (`040B:0897`)**: detecta conectado/carregando (`USB`).<br>**Dongle 2.4GHz (`040B:0897`)**: detecta conectado (`2.4G`). *Nota de hardware: o firmware do receptor XiiSound `040B:0897` não envia telemetria de bateria pela porta 2.4GHz; conecte via Bluetooth para exibir a % exata.* |
| **Controle** | **Flydigi Direwolf 4** | **Bluetooth**: leitura exata de **0–100%**.<br>**XInput (`045E:028E`)**: leitura via API XInput + telemetria `HeartBeat` (0x10) do *Flydigi Space Station* (sem conflitar com o serviço).<br>**DInput (`04B4:2412`) e Native (`37D7:*`)**: leitura direta via HID. |

## Como Usar

1. Execute **`Havaii Cavalo Gay Taskbar.exe`**.
2. Na primeira execução, o programa:
   - Cria o arquivo `config.json` ao lado do `.exe`;
   - Registra automaticamente a inicialização junto com o Windows em `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`;
   - Aparece imediatamente no canto direito da barra de tarefas (logo à esquerda do relógio/bandeja), acompanhando o tema Claro/Escuro do Windows e ocultando-se automaticamente em jogos ou vídeos em tela cheia.

## Controles e Atalhos

- **Clique Esquerdo** na barra (ou no ícone da bandeja): abre o **painel flutuante** com os 4 cards detalhados, barras de progresso e botão **Atualizar agora** / **Diagnóstico**.
- **Clique Direito** na barra (ou no ícone da bandeja): abre o menu de opções:
  - **Exibição: Barra na Taskbar (ao lado do relógio)** *(padrão)* — mostra `[ícone] %` lado a lado no canto direito da taskbar + 1 ícone discreto na bandeja.
  - **Exibição: 4 Ícones na Bandeja (System Tray)** — mostra 4 ícones individuais diretamente dentro da bandeja do sistema.
  - **Exibição: Barra + 4 Ícones na Bandeja**.
  - **Mostrar periféricos desconectados** (liga/desliga).
  - **Mover barra para esquerda / direita** (ou segure **`Shift` + arraste** a barra horizontalmente com o mouse — a posição é salva automaticamente!).
  - **Iniciar junto com o Windows** (liga/desliga no Registro do Windows).
  - **Abrir diagnóstico dos periféricos** (gera `diagnostico_bateria.txt` com todas as interfaces HID e Bluetooth detectadas).
- **Linha de comando opcional**:
  - `"Havaii Cavalo Gay Taskbar.exe" --diagnose` — gera `diagnostico_bateria.txt` sem abrir a interface.
  - `"Havaii Cavalo Gay Taskbar.exe" --enable-autostart` / `--disable-autostart` — ativa ou desativa a inicialização com o Windows.

## Como Recompilar (opcional)

```powershell
cargo build --release
Copy-Item "target\release\havaii_cavalo_gay_taskbar.exe" "Havaii Cavalo Gay Taskbar.exe" -Force
```
