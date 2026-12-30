# Congac 2.3.0 · Quick start

[Русский](#быстрый-старт) · [Source and documentation](https://github.com/tsyeyeywy-jpg/CognacEngine) · [Releases](https://github.com/tsyeyeywy-jpg/CognacEngine/releases)

1. Extract the **entire** ZIP to a writable folder on a Windows x64 PC. Keep the `native`, `bin`, `D3D12` and `shader-replace` directories beside the launcher.
2. Start **congac-launcher.exe**. In **Play**, use **+ Add title** to choose the supported executable from your own local game installation.
3. Select **Native** on compatible hardware and click **Launch title**. The launcher prepares a local Windows program and rendering data. Allow shader preparation to finish. The first run can take several minutes or longer. Classic is available for systems where Native is unavailable.
4. During play, press **F9** to cycle the performance display. Press **F10** to open graphics. **T → Performance → Enter twice** applies a 48 FPS cap with lighter settings. **T → Reset graphics** restores live graphics defaults while keeping the cap and controls. **Ctrl+Z** undoes a change and **Ctrl+Y** restores it.

**LIVE** takes effect immediately. **RESET** refreshes rendering in the same session and may briefly pause the picture. **Next start** applies when you relaunch the title. The 48 FPS cap is a target, and frame rate varies with hardware, scene and cache state.

Fresh installs start at 1280 × 720 with frame generation, hardware ray tracing and external upscalers off. Install compatible vendor libraries separately if required. The default locations are `sdk/dlss`, `sdk/fsr` and `sdk/xess`. The portable ZIP includes Direct3D 12 Agility. No game files or generated title executables are included.

The launcher checks GitHub for newer stable packages. Review them under **Updates**. Keep `data`, `mods`, `bindings.ini` and `congac-config.json` when moving to another folder.

## Быстрый старт

1. Распакуй **весь** архив в папку с правом записи. Оставь рядом с лаунчером папки `native`, `bin`, `D3D12` и `shader-replace`.
2. Открой **congac-launcher.exe** и выбери **Play → + Add title**. Укажи исполняемый файл поддерживаемой игры из своей локальной копии.
3. На совместимом ПК выбери **Native → Launch title**. Дождись подготовки программы, графических ресурсов и шейдеров. Первый запуск может занять несколько минут и дольше. Если Native недоступен, выбери Classic.
4. **F9** переключает показатели производительности. **F10** открывает графику. Нажми **T**, выбери **Performance** и дважды нажми **Enter**. Включится профиль с лимитом 48 FPS. **Reset graphics** сбрасывает графику с сохранением лимита и управления. **Ctrl+Z** отменяет изменение, **Ctrl+Y** возвращает его.

**LIVE** применяется сразу. **RESET** обновляет графику в текущей сессии с возможной короткой паузой. **Next start** вступает в силу после перезапуска игры. Лимит в 48 FPS не гарантирует такую частоту во всех сценах.

Новая установка запускается в 1280 × 720 без генерации кадров, аппаратной трассировки и внешнего масштабирования. Дополнительные библиотеки при необходимости устанавливаются в `sdk/dlss`, `sdk/fsr` и `sdk/xess`. Файлы игры в архив не входят.

Лаунчер проверяет стабильные релизы GitHub при запуске. Для установки открой **Updates**. При переносе сохрани `data`, `mods`, `bindings.ini` и `congac-config.json`.
