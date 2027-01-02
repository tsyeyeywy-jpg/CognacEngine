# Congac 2.4.5 · Quick start

[Русский](#быстрый-старт) · [Source and documentation](https://github.com/tsyeyeywy-jpg/CognacEngine) · [Releases](https://github.com/tsyeyeywy-jpg/CognacEngine/releases)

1. Extract the **entire** ZIP to a writable folder on a Windows x64 PC. Keep the `native`, `bin`, `D3D12` and `shader-replace` directories beside the launcher.
2. Start **congac-launcher.exe**. In **Play**, use **+ Add title** to choose the supported executable from your own local game installation.
3. Select **Native** on compatible hardware and click **Launch title**. The launcher prepares a local Windows program and rendering data. Allow shader preparation to finish. The first run can take several minutes or longer. Classic is available for systems where Native is unavailable.
4. During play, press **F9** to cycle the performance display. Press **F10** to open graphics. **T → Performance → Enter twice** caps the game at 48 FPS, disables frame generation and Frame Warp, and keeps resolution, draw distance, lighting and shadows. **T → Reset graphics** restores live graphics defaults while keeping the cap and controls. **Ctrl+Z** undoes a change and **Ctrl+Y** restores it.

**LIVE** takes effect immediately. **RESET** refreshes rendering in the same session and may briefly pause the picture. **Next start** applies when you relaunch the title. The 48 FPS cap is a target, and frame rate varies with hardware, scene and cache state.

### Components

AMD SDK 2.4.0 offers FSR 4.1.2 Auto and FSR FG 4.0.2 Auto separately. Use **Your GPU → Check again** after a Native run to see the providers recorded in the log. Hardware support varies.

Open **Components → Your GPU** to check the adapter, driver and Native requirements. Select **Libraries → Install for my GPU** for recommended downloads. **Import folder** checks files available offline. Close the game before replacing or rolling back a library.

Radeon supports a choice of FSR and compatible XeSS paths. Anti-Lag 2 requires driver support and pauses during frame generation. Intel Arc can use supported XeSS, XeFG and XeLL features. Radeon and Arc hardware validation is pending. NVIDIA RTX users can check NGX and opt in to experimental unsigned openNR in **DLSS 5**. Restore **Off** if unstable. Run the same route twice with identical graphics settings to compare frame times.

### PS5 Pro preset

With **Native** on, click **PS5 Pro** beside Series S and Series X. The game draws 2560 × 1440 and the upscaler of your card makes 3840 × 2160. Ray tracing is on and frame generation is off. Your frame cap, traffic and crowds stay. It is meant for 16 GB of video memory and is very heavy for an RTX 3060. Click **Series S** or **Series X** to get your earlier settings back.

### Native rendering at 900p or 1080p

On a GeForce RTX system with the DLSS runtime installed, choose **Native** and select **900p 1:1** or **1080p 1:1** from **Play → Preset** or **Graphics → Native DLAA**. Both profiles use DLAA at 100%, full texture detail, local reflection estimates and the existing view distance or higher. They use hardware ray tracing for the light, with low ray-traced shadows, and turn off frame generation, Frame Warp and Ray Reconstruction. **Graphics → Ray tracing** switches the rays off, which gains about 1 ms on an RTX 3060 and makes dark scenes darker. The new output size applies on launch. Selecting a resolution alone leaves the render scale unchanged.

Check **F9** during play. On NVIDIA cards, the overlay also shows GPU temperature, clock speed, utilization and power draw when the driver provides them. The compact display reads **900p 1:1** or **1080p 1:1** when the rendered and displayed dimensions match. An arrow shows scaling. If no render size is available, the overlay cannot confirm 1:1.

Fresh installs look at the card first. A GeForce RTX card with DXR 1.1 and at least 10 GB of video memory, from the RTX 3060 up, starts on **Cognac RTX 3060 — Enhanced 900p RT + RR**: 1600 × 900 drawn 1:1, hardware ray tracing and Ray Reconstruction on, frame generation off. The Series X settings are used from 24 GB of RAM, the Series S settings below that. The profile needs the DLSS libraries. Any other PC starts on **Medium**, **Balanced** or **Low** for its card, and **Play → Preset** says what is missing for Enhanced. The line **Now: …** there always names what is really drawn. Updating never changes saved settings: a config from an older version keeps its values, and the new start is only offered. Install compatible vendor libraries separately if required. The default locations are `sdk/dlss`, `sdk/fsr` and `sdk/xess`. The portable ZIP includes Direct3D 12 Agility. No game files or generated title executables are included.

The launcher checks GitHub for newer stable packages. Review them under **Updates**. Keep `data`, `mods`, `bindings.ini` and `congac-config.json` when moving to another folder.

## Быстрый старт

1. Распакуй **весь** архив в папку с правом записи. Оставь рядом с лаунчером папки `native`, `bin`, `D3D12` и `shader-replace`.
2. Открой **congac-launcher.exe** и выбери **Play → + Add title**. Укажи исполняемый файл поддерживаемой игры из своей локальной копии.
3. На совместимом ПК выбери **Native → Launch title**. Дождись подготовки программы, графических ресурсов и шейдеров. Первый запуск может занять несколько минут и дольше. Если Native недоступен, выбери Classic.
4. **F9** переключает показатели производительности. **F10** открывает графику. Нажми **T**, выбери **Performance** и дважды нажми **Enter**. Профиль ставит лимит 48 FPS и отключает генерацию кадров и Frame Warp. Разрешение, дальность, свет и тени сохраняются. **Reset graphics** сбрасывает графику с сохранением лимита и управления. **Ctrl+Z** отменяет изменение, **Ctrl+Y** возвращает его.

**LIVE** применяется сразу. **RESET** обновляет графику в текущей сессии с возможной короткой паузой. **Next start** вступает в силу после перезапуска игры. Лимит в 48 FPS не гарантирует такую частоту во всех сценах.

### Компоненты

В AMD SDK 2.4.0 отдельно выбираются масштабирование FSR 4.1.2 Auto и генерация кадров FSR FG 4.0.2 Auto. После игры откройте **Ваша карта → Проверить снова**. В журнале отображаются только реально созданные режимы. На RTX 3060 AMD выбирает масштабирование 3.1.6.

В разделе **Components → Your GPU** проверьте видеокарту, драйвер и требования Native. Вкладка переключается на русский язык. Нажмите **Библиотеки → Установить для моей карты** или выберите **Импорт набора**, если файлы уже есть на диске. Перед заменой и откатом закройте игру.

Для Radeon доступны FSR и совместимые режимы XeSS. Anti-Lag 2 требует поддержки драйвера и при генерации кадров приостанавливается. Для Intel Arc предусмотрены XeSS, XeFG и XeLL. Проверка на физических Radeon и Arc ещё нужна. В разделе **DLSS 5** для RTX можно проверить результат NGX, отдельно выбрать экспериментальный неподписанный openNR и сравнить два запуска на одном маршруте. При нестабильности выберите **Выкл.**

### Пресет PS5 Pro

При включённом **Native** нажми **PS5 Pro** рядом с Series S и Series X. Игра рисует 2560 × 1440, а апскейлер твоей карты делает из этого 3840 × 2160. Трассировка включена, генерация кадров выключена. Лимит FPS, трафик и толпа остаются твоими. Пресет рассчитан на 16 ГБ видеопамяти и очень тяжёл для RTX 3060. Кнопки **Series S** и **Series X** возвращают прежние настройки.

### Рендер в 900p или 1080p

На GeForce RTX с установленными библиотеками DLSS выбери **Native**, затем **900p 1:1** или **1080p 1:1** в **Play → Preset** или **Graphics → Native DLAA**. Оба профиля включают DLAA при масштабе 100%, полную детализацию текстур и расчёт отражений по освещению сцены. Дальность прорисовки сохраняется на уровне 100% или выше. Свет считает аппаратная трассировка с низким качеством трассируемых теней. Генерация кадров, Frame Warp и Ray Reconstruction отключены. Переключатель **Graphics → Ray tracing** отключает лучи: на RTX 3060 это даёт около 1 мс, а тёмные сцены становятся темнее. Размер кадра применяется при запуске игры. Если поменять только разрешение, масштаб рендера останется прежним.

Во время игры проверь **F9**. На картах NVIDIA оверлей также показывает температуру, частоту ядра, загрузку и мощность видеокарты, если драйвер передаёт эти данные. Пометка **900p 1:1** или **1080p 1:1** означает, что размеры рендера и вывода совпадают. Стрелка показывает масштабирование. Если движок ещё не сообщил разрешение рендера, отметка 1:1 не появится.

Новая установка сначала смотрит на видеокарту. GeForce RTX с DXR 1.1 и не менее чем 10 ГБ видеопамяти, начиная с RTX 3060, получает профиль **Cognac RTX 3060 — Enhanced 900p RT + RR**: 1600 × 900 без масштабирования, аппаратная трассировка и Ray Reconstruction включены, генерация кадров выключена. При 24 ГБ ОЗУ и больше берутся настройки Series X, при меньшем объёме Series S. Профилю нужны библиотеки DLSS. Остальные ПК получают **Medium**, **Balanced** или **Low** для своей карты, а **Play → Preset** объясняет, чего не хватает для Enhanced. Строка **Now: …** всегда показывает, что рисуется на самом деле. Обновление не меняет сохранённые настройки: старый конфиг остаётся как был, новый старт только предлагается. Дополнительные библиотеки при необходимости устанавливаются в `sdk/dlss`, `sdk/fsr` и `sdk/xess`. Файлы игры в архив не входят.

Лаунчер проверяет стабильные релизы GitHub при запуске. Для установки открой **Updates**. При переносе сохрани `data`, `mods`, `bindings.ini` и `congac-config.json`.
