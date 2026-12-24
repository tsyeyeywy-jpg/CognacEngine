// Cognac Launcher — the components (owner: FOUNDATION).
// Pages get this module as ctx.ui and build everything they show from it; the classes are those of
// web/css/components.css. Nothing here parses HTML: text is always text, so a value from a file or a log can never
// become markup. Every control is keyboard-reachable, has a visible focus ring and an accessible name.
//
//     const { h, card, button, toggle, field } = ctx.ui;
//     el.append(card({ title: "Display", icon: "monitor" },
//       field({ label: "Full screen", hint: "A window with no frame on top of the entire monitor.",
//               control: toggle({ checked: true, onChange: (on) => ctx.api.post("/api/config/set", { fullscreen: on }) }) })));
//
// A control's onChange may return a promise: while it runs the control keeps the new value, and when it rejects the
// control goes back to the old one and the error is reported (ctx.toast by default, see setErrorHandler).
// Controls carry small methods on the element they return: getValue(), setValue(value), setDisabled(bool), and
// set({...}) on the display components (stat, progress). CONTRACT.md lists every option.

import { icon } from "./icons.js";
import { DASH, num as formatNum, time as formatTime } from "./format.js";
import { t } from "./i18n.js";

export { icon };

// ------------------------------------------------------------------ basics

let serial = 0;

/** A new id for an element of this page ("v-12"): for aria-labelledby and the like. */
export function uid(prefix = "v") {
  serial += 1;
  return `${prefix}-${serial}`;
}

let errorHandler = (err) => console.error(err);

/** Where the components send an error of an onClick/onChange that failed. The shell sets it to a red toast. */
export function setErrorHandler(fn) {
  if (typeof fn === "function") {
    errorHandler = fn;
  }
}

/** Reports an error the way the components do (a cancelled request is not reported). */
export function report(err) {
  if (!err || err.aborted) {
    return;
  }
  try {
    errorHandler(err);
  } catch (inner) {
    console.error(inner);
  }
}

const PROPS = new Set(["value", "checked", "disabled", "selected", "indeterminate", "readOnly", "multiple",
  "tabIndex", "autofocus"]);

/** Appends children: nodes, text, numbers and (nested) arrays of them; null, undefined, true and false are skipped. */
export function append(parent, ...children) {
  for (const child of children) {
    if (child === null || child === undefined || child === false || child === true) {
      continue;
    }
    if (Array.isArray(child)) {
      append(parent, ...child);
    } else if (child instanceof Node) {
      parent.append(child);
    } else {
      parent.append(String(child));
    }
  }
  return parent;
}

/**
 * An element. attrs: class (text or array, falsy parts left out), text (its text), style (an object: CSS properties
 * and --custom properties; a style text is refused, the page's CSP forbids it), dataset ({name: value}),
 * onclick/onClick/onInput... (listeners), aria-* and every other attribute (false and null leave it out, true writes
 * it empty; aria-* write "true"/"false"). The attrs object may be left out: h("p", "text").
 */
export function h(tag, attrs, ...children) {
  const el = typeof tag === "string" ? document.createElement(tag) : tag;
  if (attrs !== null && attrs !== undefined
      && (typeof attrs !== "object" || attrs instanceof Node || Array.isArray(attrs))) {
    children.unshift(attrs);
    attrs = null;
  }
  for (const [key, value] of Object.entries(attrs || {})) {
    if (value === null || value === undefined) {
      continue;
    }
    if (key === "class" || key === "className") {
      const names = Array.isArray(value) ? value.filter(Boolean).join(" ") : String(value);
      if (names) {
        el.setAttribute("class", names);
      }
    } else if (key === "text") {
      el.textContent = String(value);
    } else if (key === "style") {
      if (typeof value === "object") {
        for (const [name, part] of Object.entries(value)) {
          if (part === null || part === undefined) {
            continue;
          }
          if (name.startsWith("--")) {
            el.style.setProperty(name, String(part));
          } else {
            el.style[name] = String(part);
          }
        }
      } else {
        console.warn("ui.h: a style text is not allowed by the page's CSP; pass an object");
      }
    } else if (key === "dataset" || key === "data") {
      for (const [name, part] of Object.entries(value)) {
        if (part !== null && part !== undefined) {
          el.dataset[name] = String(part);
        }
      }
    } else if (key.startsWith("on") && typeof value === "function") {
      el.addEventListener(key.slice(2).toLowerCase(), value);
    } else if (key.startsWith("aria-")) {
      el.setAttribute(key, String(value));
    } else if (PROPS.has(key)) {
      el[key] = value;
    } else if (value === false) {
      continue;
    } else if (value === true) {
      el.setAttribute(key, "");
    } else {
      el.setAttribute(key, String(value));
    }
  }
  return append(el, children);
}

/** Removes every child of `el` (and returns it). */
export function clear(el) {
  el.replaceChildren();
  return el;
}

function isEmptyValue(value) {
  return value === null || value === undefined || value === "" || value === DASH
    || (typeof value === "number" && !Number.isFinite(value));
}

/** el.control: the focusable element inside a component (a <label> has that getter of its own already). */
function setControl(root, control) {
  if (root !== control && !(root instanceof HTMLLabelElement)) {
    root.control = control;
  }
}

/** Runs onChange(value) and undoes the change (revert()) when it throws or its promise rejects. */
function commit(fn, value, revert) {
  if (typeof fn !== "function") {
    return;
  }
  let result;
  try {
    result = fn(value);
  } catch (err) {
    revert();
    report(err);
    return;
  }
  if (result && typeof result.then === "function") {
    result.then(null, (err) => {
      revert();
      report(err);
    });
  }
}

/**
 * A number for the eye: each digit in a cell as wide as "0" (the number font has no tabular figures), so a value
 * that changes every second does not shake. `value` is text already formatted (fmt.fps(21.4) -> "21,4") or a number.
 */
export function num(value, options = {}) {
  const textValue = isEmptyValue(value) ? DASH : String(value);
  const span = h("span", { class: ["num", options.class] });
  let run = "";
  for (const ch of textValue) {
    if (ch >= "0" && ch <= "9") {
      if (run) {
        span.append(run);
        run = "";
      }
      span.append(h("span", { class: "num__d" }, ch));
    } else {
      run += ch;
    }
  }
  if (run) {
    span.append(run);
  }
  return span;
}

/** <kbd class="kbd">: a key cap. */
export function kbd(textValue) {
  return h("kbd", { class: "kbd" }, textValue);
}

// ------------------------------------------------------------------ structure

/** The head of a page: h1 title, a lead line, the page's actions (its one primary button among them). */
export function pageHeader({ title, subtitle, actions } = {}) {
  return h("header", { class: "page-header" },
    h("div", { class: "page-header__text" },
      h("h1", { class: "page-header__title" }, title),
      subtitle ? h("p", { class: "page-header__subtitle" }, subtitle) : null),
    actions ? h("div", { class: "page-header__actions" }, actions) : null);
}

/** A titled group of cards on a page (h2). section({ title, description, actions }, ...children) */
export function section({ title, description, actions, id, class: cls } = {}, ...children) {
  const titleId = title ? uid("section") : null;
  const body = h("div", { class: "section__body" }, children);
  const root = h("section", { class: ["section", cls], id, "aria-labelledby": titleId },
    title || actions ? h("div", { class: "section__header" },
      h("div", { class: "section__text" },
        title ? h("h2", { class: "section__title", id: titleId }, title) : null,
        description ? h("p", { class: "section__description" }, description) : null),
      actions ? h("div", { class: "section__actions" }, actions) : null) : null,
    body);
  root.body = body;
  return root;
}

/**
 * A card: level 1 is a glass panel, `tile: true` the flat level 2 inside one.
 * card({ title, subtitle, icon, actions, footer, tone: "ok"|"warn"|"bad"|"accent", tile, flush, class, id }, ...body)
 * el.body is the body element (to append to later); el.setTone(tone).
 */
export function card({ title, subtitle, icon: iconName, actions, footer, tone, tile, flush, class: cls, id } = {},
  ...children) {
  const titleId = title ? uid("card") : null;
  const root = h(title ? "section" : "div", {
    class: ["card", tile && "card--tile", flush && "card--flush", cls], id, "aria-labelledby": titleId,
    "data-tone": tone,
  });
  if (title || iconName || actions) {
    root.append(h("div", { class: "card__header" },
      iconName ? h("div", { class: "card__icon" }, icon(iconName)) : null,
      h("div", { class: "card__heading" },
        title ? h(tile ? "h4" : "h3", { class: "card__title", id: titleId }, title) : null,
        subtitle ? h("p", { class: "card__subtitle" }, subtitle) : null),
      actions ? h("div", { class: "card__actions" }, actions) : null));
  }
  const body = h("div", { class: "card__body" }, children);
  if (children.length || !footer) {
    root.append(body);
  }
  if (footer) {
    root.append(h("div", { class: "card__footer" }, footer));
  }
  root.body = body;
  root.setTone = (next) => {
    if (next) {
      root.dataset.tone = next;
    } else {
      delete root.dataset.tone;
    }
  };
  return root;
}

/** A responsive grid: as many columns of at least `min` as fit (or exactly `cols`). grid({ min: "16rem" }, ...) */
export function grid({ min = "18rem", cols, gap, class: cls } = {}, ...children) {
  return h("div", {
    class: ["grid", cls],
    style: {
      gridTemplateColumns: cols ? `repeat(${cols}, minmax(0, 1fr))` : `repeat(auto-fill, minmax(min(${min}, 100%), 1fr))`,
      gap,
    },
  }, children);
}

/** A wrapping row of things (.row), centred on the cross axis. */
export function row(...children) {
  return h("div", { class: "row" }, children);
}

/** A column of things (.stack). */
export function stack(...children) {
  return h("div", { class: "stack" }, children);
}

// ------------------------------------------------------------------ buttons

function wireClick(el, onClick) {
  if (typeof onClick !== "function") {
    return;
  }
  el.addEventListener("click", async (event) => {
    if (el.classList.contains("is-loading") || el.getAttribute("aria-disabled") === "true") {
      event.preventDefault();
      return;
    }
    let result;
    try {
      result = onClick(event);
    } catch (err) {
      report(err);
      return;
    }
    if (result && typeof result.then === "function") {
      el.setLoading(true);
      try {
        await result;
      } catch (err) {
        report(err);
      } finally {
        el.setLoading(false);
      }
    }
  });
}

/**
 * A button. kind: "primary" (one a page), "secondary" (default), "ghost", "danger", "danger-solid"; size: "s", "m",
 * "l", "xl"; icon / iconRight: icon names. onClick may return a promise: the button shows a spinner meanwhile and a
 * rejection is reported. el.setLoading(bool), el.setDisabled(bool), el.setLabel(text).
 */
export function button({ label, icon: iconName, iconRight, kind = "secondary", size = "m", block, disabled, title,
  ariaLabel, type = "button", onClick, class: cls, iconOnly } = {}) {
  const el = h("button", {
    type,
    class: ["btn", `btn--${kind}`, size !== "m" && `btn--${size}`, block && "btn--block", iconOnly && "icon-btn", cls],
    title, "aria-label": ariaLabel, disabled: Boolean(disabled),
  });
  const labelEl = iconOnly ? null : h("span", { class: "btn__label" }, label);
  append(el, iconName ? icon(iconName, { class: "btn__icon" }) : null, labelEl,
    iconRight ? icon(iconRight, { class: "btn__icon" }) : null);
  let spinnerEl = null;
  el.setLoading = (on) => {
    el.classList.toggle("is-loading", Boolean(on));
    el.setAttribute("aria-busy", on ? "true" : "false");
    if (on && !spinnerEl) {
      spinnerEl = h("span", { class: "spinner spinner--s", "aria-hidden": "true" });
      el.prepend(spinnerEl);
    } else if (!on && spinnerEl) {
      spinnerEl.remove();
      spinnerEl = null;
    }
  };
  el.setDisabled = (on) => {
    el.disabled = Boolean(on);
  };
  el.setLabel = (next) => {
    if (labelEl) {
      labelEl.textContent = next;
    } else {
      el.setAttribute("aria-label", next);
      el.title = next;
    }
  };
  wireClick(el, onClick);
  return el;
}

/** A square button with an icon only: `label` is its accessible name and tooltip (required). */
export function iconButton({ icon: iconName, label, kind = "ghost", size = "m", onClick, disabled, pressed,
  class: cls } = {}) {
  const el = button({ icon: iconName, kind, size, onClick, disabled, title: label, ariaLabel: label, class: cls,
    iconOnly: true });
  if (pressed !== undefined) {
    el.setAttribute("aria-pressed", pressed ? "true" : "false");
  }
  return el;
}

/** A spinner; with `label` it is a row with that text. spinner({ size: "s"|"m"|"l", label }) */
export function spinner({ size = "m", label } = {}) {
  const wheel = h("span", { class: ["spinner", size !== "m" && `spinner--${size}`], "aria-hidden": "true" });
  if (!label) {
    return h("span", { class: "spinner-row", role: "status", "aria-label": t("Load") }, wheel);
  }
  return h("span", { class: "spinner-row", role: "status" }, wheel, h("span", {}, label));
}

/** A placeholder while something loads: `lines` grey lines, or a block of `height`. */
export function skeleton({ lines = 3, height } = {}) {
  const root = h("div", { class: "skeleton", "aria-busy": "true", "aria-label": t("Load") });
  if (height) {
    root.append(h("div", { class: "skeleton__block", style: { height } }));
  } else {
    for (let i = 0; i < lines; i += 1) {
      root.append(h("div", { class: "skeleton__line" }));
    }
  }
  return root;
}

// ------------------------------------------------------------------ controls

/**
 * An on/off switch (role="switch"). toggle({ checked, onChange(on), label, ariaLabel, disabled })
 * With `label` it comes in a clickable row with that text; el.control is the switch itself.
 */
export function toggle({ checked = false, onChange, label, ariaLabel, disabled, id } = {}) {
  const sw = h("button", {
    type: "button", role: "switch", class: "toggle", id, "aria-checked": checked ? "true" : "false",
    "aria-label": label ? null : ariaLabel, disabled: Boolean(disabled),
  }, h("span", { class: "toggle__thumb", "aria-hidden": "true" }));
  const get = () => sw.getAttribute("aria-checked") === "true";
  const set = (on) => sw.setAttribute("aria-checked", on ? "true" : "false");
  sw.addEventListener("click", (event) => {
    event.preventDefault();
    if (sw.disabled) {
      return;
    }
    const before = get();
    set(!before);
    commit(onChange, !before, () => set(before));
  });
  const root = label ? h("label", { class: "toggle-row" }, sw, h("span", {}, label)) : sw;
  setControl(root, sw);
  root.getValue = get;
  root.setValue = (on) => set(Boolean(on));
  root.setDisabled = (on) => {
    sw.disabled = Boolean(on);
  };
  return root;
}

const POPOVER = typeof HTMLElement !== "undefined" && Object.prototype.hasOwnProperty.call(HTMLElement.prototype,
  "popover");

function showLayer(el) {
  if (POPOVER) {
    el.setAttribute("popover", "manual");
    if (!el.matches(":popover-open")) {
      el.showPopover();
    }
  } else {
    el.classList.add("is-open");
  }
}

function hideLayer(el) {
  if (POPOVER && el.matches(":popover-open")) {
    el.hidePopover();
  }
  el.classList.remove("is-open");
}

/**
 * A drop-down list (the select-only combobox of the ARIA practices: focus stays on the button, the arrows move in
 * the list, Enter picks, Esc closes, a letter jumps). options: [{ value, label, hint, disabled }].
 * select({ options, value, onChange(value), placeholder, ariaLabel, block, disabled })
 * el.setOptions(options), el.getValue(), el.setValue(value), el.setDisabled(bool).
 */
export function select({ options = [], value, onChange, placeholder = t("Choose"), ariaLabel, block, disabled,
  id } = {}) {
  let items = options.slice();
  let current = value;
  let active = -1;
  let open = false;
  let typed = "";
  let typedAt = 0;
  const listId = uid("listbox");
  const valueEl = h("span", { class: "select__value" });
  const btn = h("button", {
    type: "button", role: "combobox", class: ["select", block && "select--block"], id,
    "aria-haspopup": "listbox", "aria-expanded": "false", "aria-controls": listId, "aria-label": ariaLabel,
    "aria-disabled": disabled ? "true" : null,
  }, valueEl, icon("chevron-down", { class: "select__chevron" }));
  const list = h("div", { class: "select-list", role: "listbox", id: listId, tabindex: "-1" });
  list.addEventListener("mousedown", (event) => event.preventDefault());   // the focus stays on the button

  const indexOf = (v) => items.findIndex((item) => item.value === v);
  const isDisabled = () => btn.getAttribute("aria-disabled") === "true";

  function paintValue() {
    const found = items[indexOf(current)];
    valueEl.textContent = found ? found.label : placeholder;
    valueEl.classList.toggle("is-placeholder", !found);
  }

  function renderList() {
    list.replaceChildren();
    items.forEach((item, index) => {
      const option = h("div", {
        class: ["select-option", index === active && "is-active"], role: "option", id: `${listId}-${index}`,
        "aria-selected": item.value === current ? "true" : "false", "aria-disabled": item.disabled ? "true" : null,
      },
      h("span", {}, item.label),
      icon("check", { class: "select-option__check" }),
      item.hint ? h("span", { class: "select-option__hint" }, item.hint) : null);
      option.addEventListener("click", () => pick(index));
      option.addEventListener("pointermove", () => setActive(index, false));
      list.append(option);
    });
  }

  function setActive(index, scroll = true) {
    active = index;
    for (const [i, option] of [...list.children].entries()) {
      option.classList.toggle("is-active", i === index);
    }
    if (index >= 0) {
      btn.setAttribute("aria-activedescendant", `${listId}-${index}`);
      if (scroll && list.children[index]) {
        list.children[index].scrollIntoView({ block: "nearest" });
      }
    } else {
      btn.removeAttribute("aria-activedescendant");
    }
  }

  function place() {
    const rect = btn.getBoundingClientRect();
    list.style.minWidth = `${Math.round(rect.width)}px`;
    list.style.left = `${Math.round(Math.max(8, Math.min(rect.left, window.innerWidth - list.offsetWidth - 8)))}px`;
    const below = rect.bottom + 4;
    const height = list.offsetHeight;
    const top = below + height > window.innerHeight - 8 && rect.top - height - 4 > 8 ? rect.top - height - 4 : below;
    list.style.top = `${Math.round(top)}px`;
  }

  function outside(event) {
    if (!btn.contains(event.target) && !list.contains(event.target)) {
      close();
    }
  }

  function onScroll(event) {
    if (!list.contains(event.target)) {
      close();
    }
  }

  function openList() {
    if (open || isDisabled()) {
      return;
    }
    open = true;
    renderList();
    (btn.closest("dialog") || document.body).append(list);
    showLayer(list);
    place();
    btn.setAttribute("aria-expanded", "true");
    setActive(Math.max(0, indexOf(current)));
    document.addEventListener("pointerdown", outside, true);
    window.addEventListener("resize", close);
    document.addEventListener("scroll", onScroll, true);
  }

  function close() {
    if (!open) {
      return;
    }
    open = false;
    hideLayer(list);
    list.remove();
    btn.setAttribute("aria-expanded", "false");
    btn.removeAttribute("aria-activedescendant");
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("resize", close);
    document.removeEventListener("scroll", onScroll, true);
  }

  function pick(index) {
    const item = items[index];
    if (!item || item.disabled) {
      return;
    }
    close();
    btn.focus();
    if (item.value === current) {
      return;
    }
    const before = current;
    current = item.value;
    paintValue();
    commit(onChange, current, () => {
      current = before;
      paintValue();
    });
  }

  function step(from, delta) {
    for (let i = from + delta; i >= 0 && i < items.length; i += delta) {
      if (!items[i].disabled) {
        return i;
      }
    }
    return from;
  }

  btn.addEventListener("click", () => (open ? close() : openList()));
  btn.addEventListener("blur", () => close());
  btn.addEventListener("keydown", (event) => {
    if (isDisabled()) {
      return;
    }
    const key = event.key;
    if (!open) {
      if (["ArrowDown", "ArrowUp", "Enter", " ", "Home", "End"].includes(key)) {
        event.preventDefault();
        openList();
        if (key === "Home") {
          setActive(step(-1, 1));
        } else if (key === "End") {
          setActive(step(items.length, -1));
        }
      }
      return;
    }
    if (key === "ArrowDown" || key === "ArrowUp") {
      event.preventDefault();
      setActive(step(active, key === "ArrowDown" ? 1 : -1));
    } else if (key === "Home" || key === "End") {
      event.preventDefault();
      setActive(key === "Home" ? step(-1, 1) : step(items.length, -1));
    } else if (key === "PageDown" || key === "PageUp") {
      event.preventDefault();
      let next = active;
      for (let i = 0; i < 8; i += 1) {
        next = step(next, key === "PageDown" ? 1 : -1);
      }
      setActive(next);
    } else if (key === "Enter" || key === " ") {
      event.preventDefault();
      pick(active);
    } else if (key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (key === "Tab") {
      close();
    } else if (key.length === 1 && /\S/.test(key)) {
      const now = Date.now();
      typed = now - typedAt > 700 ? key.toLowerCase() : typed + key.toLowerCase();
      typedAt = now;
      const found = items.findIndex((item) => !item.disabled && String(item.label).toLowerCase().startsWith(typed));
      if (found >= 0) {
        setActive(found);
      }
    }
  });

  paintValue();
  btn.getValue = () => current;
  btn.setValue = (next) => {
    current = next;
    paintValue();
    if (open) {
      renderList();
    }
  };
  btn.setOptions = (next) => {
    items = (next || []).slice();
    paintValue();
    if (open) {
      renderList();
    }
  };
  btn.setDisabled = (on) => {
    if (on) {
      btn.setAttribute("aria-disabled", "true");
      close();
    } else {
      btn.removeAttribute("aria-disabled");
    }
  };
  btn.close = close;
  return btn;
}

/**
 * A range slider with its value written beside it. format(value) -> text for the value (and for a screen reader);
 * onInput(value) while it moves, onChange(value) when it is let go.
 * slider({ min, max, step, value, onInput, onChange, format, ariaLabel, disabled })
 * el.control is the <input type="range">.
 */
export function slider({ min = 0, max = 100, step = 1, value, onInput, onChange, format = (v) => formatNum(v, 2,
  { trim: true }), ariaLabel, disabled } = {}) {
  const input = h("input", {
    type: "range", class: "slider__input", min, max, step, "aria-label": ariaLabel, disabled: Boolean(disabled),
  });
  input.value = String(value === undefined || value === null ? min : value);
  const out = h("output", { class: "slider__value", "aria-hidden": "true" });
  const root = h("div", { class: ["slider", disabled && "is-disabled"] }, input, out);
  let last = Number(input.value);

  function paint() {
    const v = Number(input.value);
    const span = Number(max) - Number(min);
    const share = span > 0 ? ((v - Number(min)) / span) * 100 : 0;
    input.style.setProperty("--p", `${share}%`);
    const shown = format(v);
    out.textContent = shown;
    input.setAttribute("aria-valuetext", shown);
  }

  input.addEventListener("input", () => {
    paint();
    if (typeof onInput === "function") {
      onInput(Number(input.value));
    }
  });
  input.addEventListener("change", () => {
    const before = last;
    last = Number(input.value);
    commit(onChange, last, () => {
      last = before;
      input.value = String(before);
      paint();
    });
  });
  paint();
  root.control = input;
  root.getValue = () => Number(input.value);
  root.setValue = (next) => {
    input.value = String(next);
    last = Number(input.value);
    paint();
  };
  root.setDisabled = (on) => {
    input.disabled = Boolean(on);
    root.classList.toggle("is-disabled", Boolean(on));
  };
  return root;
}

/**
 * A row of mutually exclusive choices (role="radiogroup"; the arrows move and choose).
 * options: [{ value, label, icon, disabled, title }]. segmented({ options, value, onChange, ariaLabel, size: "s",
 * block, disabled }). A disabled option keeps its `title` as the reason it is off.
 */
export function segmented({ options = [], value, onChange, ariaLabel, size, block, disabled } = {}) {
  let current = value;
  const root = h("div", {
    class: ["seg", size === "s" && "seg--s", block && "seg--block"], role: "radiogroup", "aria-label": ariaLabel,
    "aria-disabled": disabled ? "true" : null,
  });
  const buttons = options.map((option) => {
    const item = h("button", {
      type: "button", role: "radio", class: "seg__item", title: option.title,
      "aria-checked": option.value === current ? "true" : "false",
      "aria-disabled": option.disabled ? "true" : null,
    }, option.icon ? icon(option.icon) : null, option.label !== undefined ? h("span", {}, option.label) : null);
    if (option.label === undefined && option.title) {
      item.setAttribute("aria-label", option.title);
    }
    item.addEventListener("click", () => choose(option.value, false));
    root.append(item);
    return item;
  });

  const enabled = (index) => !options[index].disabled && root.getAttribute("aria-disabled") !== "true";

  function paint() {
    let focusable = options.findIndex((option) => option.value === current);
    if (focusable < 0) {
      focusable = options.findIndex((_option, index) => enabled(index));
    }
    buttons.forEach((item, index) => {
      item.setAttribute("aria-checked", options[index].value === current ? "true" : "false");
      item.tabIndex = index === focusable ? 0 : -1;
    });
  }

  function choose(next, focus) {
    const index = options.findIndex((option) => option.value === next);
    if (index < 0 || !enabled(index)) {
      return;
    }
    if (focus) {
      buttons[index].focus();
    }
    if (next === current) {
      return;
    }
    const before = current;
    current = next;
    paint();
    commit(onChange, current, () => {
      current = before;
      paint();
    });
  }

  root.addEventListener("keydown", (event) => {
    const keys = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };
    if (!(event.key in keys) && event.key !== "Home" && event.key !== "End") {
      return;
    }
    event.preventDefault();
    const from = Math.max(0, options.findIndex((option) => option.value === current));
    const order = event.key === "Home" ? [...options.keys()]
      : event.key === "End" ? [...options.keys()].reverse()
        : Array.from({ length: options.length - 1 }, (_x, i) => (from + (i + 1) * keys[event.key] + options.length * 2)
          % options.length);
    const next = order.find((index) => enabled(index));
    if (next !== undefined) {
      choose(options[next].value, true);
    }
  });

  paint();
  root.getValue = () => current;
  root.setValue = (next) => {
    current = next;
    paint();
  };
  root.setDisabled = (on) => {
    if (on) {
      root.setAttribute("aria-disabled", "true");
    } else {
      root.removeAttribute("aria-disabled");
    }
    paint();
  };
  return root;
}

/**
 * A text box. input({ value, placeholder, icon, type, mono, block, ariaLabel, maxLength, disabled, onInput(value),
 * onChange(value) (on Enter and when it loses focus), onEnter(value) }). el.control is the <input>.
 */
export function input({ value = "", placeholder, icon: iconName, type = "text", mono, block, ariaLabel, maxLength,
  disabled, onInput, onChange, onEnter, id } = {}) {
  const field = h("input", {
    class: "input__field", type, placeholder, "aria-label": ariaLabel, maxlength: maxLength, id,
    disabled: Boolean(disabled), spellcheck: "false", autocomplete: "off",
  });
  field.value = String(value ?? "");
  const root = h("label", { class: ["input", mono && "input--mono", block && "input--block", disabled && "is-disabled"] },
    iconName ? icon(iconName) : null, field);
  let last = field.value;
  const changed = () => {
    if (field.value === last) {
      return;
    }
    const before = last;
    last = field.value;
    commit(onChange, last, () => {
      last = before;
      field.value = before;
    });
  };
  field.addEventListener("input", () => typeof onInput === "function" && onInput(field.value));
  field.addEventListener("change", changed);
  field.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      changed();
      if (typeof onEnter === "function") {
        // As onChange: a throw or a rejected promise is reported, not left unhandled.
        try {
          const result = onEnter(field.value);
          if (result && typeof result.then === "function") {
            result.then(null, report);
          }
        } catch (err) {
          report(err);
        }
      }
    }
  });
  setControl(root, field);
  root.getValue = () => field.value;
  root.setValue = (next) => {
    field.value = String(next ?? "");
    last = field.value;
  };
  root.setDisabled = (on) => {
    field.disabled = Boolean(on);
    root.classList.toggle("is-disabled", Boolean(on));
  };
  return root;
}

/**
 * A setting's row: its label (with badges after it), a hint under it, an optional note (tone ok|warn|bad), and the
 * control on the right (under it with `stack`). The control is labelled by the label and described by the hint.
 * field({ label, hint, note: { text, tone, icon }, badges: [badge(...)], control, stack, disabled })
 * el.setNote(note|null), el.setHint(text), el.setDisabled(bool) (greys the label; the control is set by itself).
 */
export function field({ label, hint, note, badges, control, stack: stacked, disabled, id } = {}) {
  const labelId = uid("field");
  const hintId = uid("hint");
  const labelEl = h("div", { class: "field__label", id: labelId }, h("span", {}, label), badges);
  const hintEl = h("p", { class: "field__hint", id: hintId, hidden: !hint }, hint || "");
  const noteSlot = h("div");
  const text = h("div", { class: "field__text" }, labelEl, hintEl);
  const root = h("div", {
    class: ["field", stacked && "field--stack", disabled && "is-disabled"], id, role: "group",
    "aria-labelledby": labelId,
  }, text, control ? h("div", { class: "field__control" }, control) : null);
  const target = control ? (control.control || control) : null;
  if (target && target.setAttribute && !target.hasAttribute("aria-label") && !target.hasAttribute("aria-labelledby")) {
    target.setAttribute("aria-labelledby", labelId);
  }
  if (target && target.setAttribute && hint) {
    target.setAttribute("aria-describedby", hintId);
  }
  root.setNote = (next) => {
    noteSlot.remove();
    noteSlot.replaceChildren();
    if (!next || !next.text) {
      return;
    }
    const tone = next.tone || null;
    const iconName = next.icon || (tone === "bad" || tone === "warn" ? "alert" : tone === "ok" ? "check" : "info");
    const noteEl = h("p", { class: "field__note", "data-tone": tone }, icon(iconName), h("span", {}, next.text));
    noteSlot.append(noteEl);
    text.append(noteSlot);
  };
  root.setHint = (next) => {
    hintEl.textContent = next || "";
    hintEl.hidden = !next;
  };
  root.setDisabled = (on) => root.classList.toggle("is-disabled", Boolean(on));
  root.setNote(note);
  return root;
}

/**
 * What the runtime does not have, with the true reason: a dashed note in place of a control.
 * unavailable("needed RTX 40/50") -> "Unavailable" over that reason. unavailable(reason, { title, icon })
 */
export function unavailable(reason, { title = t("Not available"), icon: iconName = "lock" } = {}) {
  return h("div", { class: "unavailable", role: "note" },
    icon(iconName),
    h("div", {},
      h("div", { class: "unavailable__title" }, title),
      reason ? h("div", {}, reason) : null));
}

// ------------------------------------------------------------------ showing values

/**
 * A measured value: label, the number big, its unit, a hint under it. A value that is not there (null, undefined,
 * "", NaN, the em dash) shows the em dash, greyed, and `why` as its hint: why there is no number yet.
 * stat({ label, value, unit, hint, why, icon, tone: "ok"|"warn"|"bad"|"accent"|"gradient", size: "s"|"m"|"l"|"xl",
 * plain }) -> el; el.set({ value, unit, hint, why, tone }) changes what is shown.
 */
export function stat({ label, value, unit, hint, why, icon: iconName, tone, size = "m", plain, digits,
  class: cls } = {}) {
  const numberEl = h("span", { class: "stat__number" });
  const unitEl = h("span", { class: "stat__unit" });
  const hintEl = h("div", { class: "stat__hint" });
  const labelEl = h("div", { class: "stat__label" }, iconName ? icon(iconName) : null, h("span", {}, label));
  const root = h("div", { class: ["stat", size !== "m" && `stat--${size}`, plain && "stat--plain", cls] },
    labelEl, h("div", { class: "stat__value" }, numberEl, unitEl), hintEl);
  const shown = { value, unit, hint, why, tone, digits };
  root.set = (next = {}) => {
    Object.assign(shown, next);
    const empty = isEmptyValue(shown.value);
    root.classList.toggle("is-empty", empty);
    let shownValue = shown.value;
    if (!empty && typeof shownValue === "number") {
      shownValue = formatNum(shownValue, Number.isFinite(shown.digits) ? shown.digits
        : (Number.isInteger(shownValue) ? 0 : 1));
    }
    numberEl.replaceChildren(num(empty ? DASH : shownValue));
    unitEl.textContent = empty ? "" : (shown.unit || "");
    unitEl.hidden = empty || !shown.unit;
    const hintText = empty && shown.why ? shown.why : shown.hint;
    hintEl.textContent = hintText || "";
    hintEl.hidden = !hintText;
    if (shown.tone) {
      root.dataset.tone = shown.tone;
    } else {
      delete root.dataset.tone;
    }
  };
  root.set();
  return root;
}

/**
 * A progress bar. value: a share 0..1; or done and total; neither (null) makes it indeterminate. text: what is
 * written on the right (by default the percentage). tone: "ok"|"warn"|"bad"|"quiet"; size: "s"|"m"|"l".
 * progress({ label, value, done, total, text, tone, size }) -> el; el.set({...}).
 */
export function progress({ label, value, done, total, text: textValue, tone, size = "m" } = {}) {
  const labelEl = h("span", { class: "progress__label" });
  const textEl = h("span", { class: "progress__text" });
  const fill = h("div", { class: "progress__fill" });
  const track = h("div", { class: "progress__track", role: "progressbar", "aria-valuemin": "0", "aria-valuemax": "100" },
    fill);
  const head = h("div", { class: "progress__head" }, labelEl, textEl);
  const root = h("div", { class: ["progress", size !== "m" && `progress--${size}`] }, head, track);
  const shown = { label, value, done, total, text: textValue, tone };
  root.set = (next = {}) => {
    Object.assign(shown, next);
    let share = shown.value;
    if ((share === null || share === undefined) && Number.isFinite(shown.done) && Number.isFinite(shown.total)
        && shown.total > 0) {
      share = shown.done / shown.total;
    }
    const known = typeof share === "number" && Number.isFinite(share);
    const clamped = known ? Math.max(0, Math.min(1, share)) : 0;
    root.classList.toggle("is-indeterminate", !known);
    fill.style.setProperty("--value", `${(clamped * 100).toFixed(2)}%`);
    const words = shown.text !== undefined && shown.text !== null ? String(shown.text)
      : known ? `${Math.round(clamped * 100)} %` : "";
    labelEl.textContent = shown.label || "";
    textEl.textContent = words;
    head.hidden = !shown.label && !words;
    if (shown.label) {
      track.setAttribute("aria-label", shown.label);
    }
    if (known) {
      track.setAttribute("aria-valuenow", String(Math.round(clamped * 100)));
    } else {
      track.removeAttribute("aria-valuenow");
    }
    if (words) {
      track.setAttribute("aria-valuetext", words);
    }
    if (shown.tone) {
      root.dataset.tone = shown.tone;
    } else {
      delete root.dataset.tone;
    }
  };
  root.set();
  return root;
}

/**
 * A chip: a short label in a pill. With onClick it is a button (pressed: true|false makes it a toggle); with onRemove
 * it has an x. chip({ label, icon, tone: "ok"|"warn"|"bad"|"accent"|"info", pressed, onClick, onRemove, title })
 */
export function chip({ label, icon: iconName, tone, pressed, onClick, onRemove, removeLabel = t("Remove"), title } = {}) {
  const clickable = typeof onClick === "function";
  const root = h(clickable ? "button" : "span", {
    type: clickable ? "button" : null, class: "chip", "data-tone": tone, title,
    "aria-pressed": clickable && pressed !== undefined ? (pressed ? "true" : "false") : null,
  }, iconName ? icon(iconName) : null, h("span", { class: "chip__label" }, label));
  if (clickable) {
    root.addEventListener("click", (event) => {
      if (pressed !== undefined) {
        pressed = !pressed;
        root.setAttribute("aria-pressed", pressed ? "true" : "false");
      }
      try {
        const result = onClick(event, pressed);
        if (result && typeof result.then === "function") {
          result.then(null, report);
        }
      } catch (err) {
        report(err);
      }
    });
  }
  if (typeof onRemove === "function") {
    const x = h("button", { type: "button", class: "chip__remove", "aria-label": `${removeLabel}: ${label}`,
      title: removeLabel }, icon("x"));
    x.addEventListener("click", (event) => {
      event.stopPropagation();
      onRemove(event);
    });
    root.append(x);
  }
  return root;
}

/** A small label: badge("experimentally", "warn"). tone: "ok"|"warn"|"bad"|"accent"|"info" or none. */
export function badge(textValue, tone) {
  return h("span", { class: "badge", "data-tone": tone }, textValue);
}

const BANNER_ICONS = { info: "info", ok: "check-circle", warn: "alert", bad: "x-circle" };

/**
 * An inline message: an error with its real text, a warning, a note. kind: "info"|"ok"|"warn"|"bad".
 * banner({ kind, title, text, icon, actions, onClose }) — "bad" is announced at once (role="alert").
 */
export function banner({ kind = "info", title, text: textValue, icon: iconName, actions, onClose } = {}) {
  const root = h("div", { class: "banner", "data-kind": kind, role: kind === "bad" ? "alert" : "status" },
    h("div", { class: "banner__icon" }, icon(iconName || BANNER_ICONS[kind] || "info")),
    h("div", { class: "banner__body" },
      title ? h("div", { class: "banner__title" }, title) : null,
      textValue ? h("div", { class: "banner__text" }, textValue) : null));
  const tail = h("div", { class: "banner__actions" }, actions);
  if (typeof onClose === "function") {
    tail.append(iconButton({ icon: "x", label: t("Hide"), size: "s", onClick: () => {
      root.remove();
      onClose();
    } }));
  }
  if (tail.childNodes.length) {
    root.append(tail);
  }
  return root;
}

/**
 * An empty state: an icon, a title and one sentence, and maybe one action.
 * emptyState({ icon, title, text, action, compact })
 */
export function emptyState({ icon: iconName = "info", title, text: textValue, action, compact } = {}) {
  return h("div", { class: ["empty", compact && "empty--compact"] },
    h("div", { class: "empty__icon" }, icon(iconName)),
    title ? h("div", { class: "empty__title" }, title) : null,
    textValue ? h("p", { class: "empty__text" }, textValue) : null,
    action ? h("div", { class: "empty__action" }, action) : null);
}

/** Label and value rows (a <dl>). kv([[label, value, hint], ...], { stack }) — a value may be a node. */
export function kv(rows = [], { stack: stacked } = {}) {
  const root = h("dl", { class: ["kv", stacked && "kv--stack"] });
  for (const [label, value, hint] of rows) {
    root.append(h("div", { class: "kv__row" },
      h("dt", { class: "kv__label" }, label),
      h("dd", { class: "kv__value" }, isEmptyValue(value) ? DASH : value,
        hint ? h("span", { class: "kv__hint" }, hint) : null)));
  }
  return root;
}

function defaultTone(line) {
  if (/^@leonida /.test(line)) {
    return "dim";
  }
  if (/\b(error|fatal|panic|failed|exception)\b|mistake|failed/i.test(line)) {
    return "bad";
  }
  if (/\bwarn(ing)?\b|warning/i.test(line)) {
    return "warn";
  }
  return null;
}

/**
 * A log box (monospace, selectable, keeps the newest `max` lines, follows the end unless scrolled up).
 * logView({ lines, nowrap, empty, tone(line) -> "bad"|"warn"|"ok"|"dim"|null, max, label })
 * el.append(lines) adds, el.setLines(lines) replaces, el.clear().
 */
export function logView({ lines = [], nowrap, empty = t("Empty for now."), tone = defaultTone, max = 4000,
  label = t("Log") } = {}) {
  const root = h("div", { class: ["log", nowrap && "log--nowrap"], role: "log", "aria-label": label, tabindex: "0" });
  const nativeAppend = root.append.bind(root);
  const emptyEl = h("div", { class: "log__empty" }, empty);
  let count = 0;
  function add(items) {
    const atEnd = root.scrollHeight - root.scrollTop - root.clientHeight < 24;
    if (count === 0) {
      emptyEl.remove();
    }
    const frag = document.createDocumentFragment();
    for (const line of items) {
      const textLine = String(line);
      frag.append(h("div", { class: "log__line", "data-tone": tone ? tone(textLine) : null }, textLine));
      count += 1;
    }
    nativeAppend(frag);
    while (count > max && root.firstChild) {
      root.firstChild.remove();
      count -= 1;
    }
    if (atEnd) {
      root.scrollTop = root.scrollHeight;
    }
  }
  root.clear = () => {
    root.replaceChildren(emptyEl);
    count = 0;
  };
  root.setLines = (items) => {
    root.clear();
    if (items && items.length) {
      add(items);
      root.scrollTop = root.scrollHeight;
    }
  };
  // append(lines) and append("a line", ...) add log lines; a node is appended as usual.
  root.append = (...args) => {
    if (args.length === 1 && Array.isArray(args[0])) {
      add(args[0]);
    } else if (args.every((arg) => typeof arg === "string")) {
      add(args);
    } else {
      nativeAppend(...args);
    }
  };
  nativeAppend(emptyEl);
  if (lines.length) {
    add(lines);
  }
  return root;
}

// ------------------------------------------------------------------ table

/**
 * A table. columns: [{ key, label, align: "right"|"center", mono, nowrap, width, sortable, sortValue(row),
 * render(row, index) -> node|text }], rows: objects. empty: text or a node for no rows. onRowClick(row) makes rows
 * clickable (and Enter on a focused row). sort: { key, dir: "asc"|"desc" }.
 * table({ columns, rows, empty, dense, onRowClick, sort, caption }) -> el; el.setRows(rows).
 */
export function table({ columns = [], rows = [], empty = t("Empty."), dense, onRowClick, sort, caption } = {}) {
  let data = rows.slice();
  let order = sort ? { key: sort.key, dir: sort.dir === "desc" ? "desc" : "asc" } : null;
  const tbody = h("tbody");
  const headRow = h("tr");
  const tbl = h("table", { class: ["table", dense && "table--dense"] },
    caption ? h("caption", { class: "visually-hidden" }, caption) : null,
    h("thead", {}, headRow), tbody);
  const wrap = h("div", { class: "table-wrap" }, tbl);

  const heads = columns.map((column) => {
    const th = h("th", { scope: "col", "data-align": column.align, style: { width: column.width } });
    if (column.sortable) {
      const sortBtn = h("button", { type: "button", class: "table__sort" }, h("span", {}, column.label),
        icon("chevron-down"));
      sortBtn.addEventListener("click", () => {
        order = order && order.key === column.key
          ? { key: column.key, dir: order.dir === "asc" ? "desc" : "asc" }
          : { key: column.key, dir: "asc" };
        render();
      });
      th.append(sortBtn);
    } else {
      th.append(column.label ?? "");
    }
    headRow.append(th);
    return th;
  });

  function sortValue(column, item) {
    const value = column.sortValue ? column.sortValue(item) : item[column.key];
    return value === null || value === undefined ? "" : value;
  }

  function render() {
    heads.forEach((th, index) => {
      const column = columns[index];
      if (column.sortable) {
        th.setAttribute("aria-sort", order && order.key === column.key
          ? (order.dir === "asc" ? "ascending" : "descending") : "none");
      }
    });
    let list = data;
    if (order) {
      const column = columns.find((c) => c.key === order.key);
      if (column) {
        list = data.slice().sort((a, b) => {
          const x = sortValue(column, a);
          const y = sortValue(column, b);
          const cmp = typeof x === "number" && typeof y === "number" ? x - y
            : String(x).localeCompare(String(y), "ru", { numeric: true });
          return order.dir === "asc" ? cmp : -cmp;
        });
      }
    }
    tbody.replaceChildren();
    if (!list.length) {
      tbody.append(h("tr", {}, h("td", { colspan: Math.max(1, columns.length) },
        empty instanceof Node ? empty : emptyState({ compact: true, icon: "info", text: empty }))));
      return;
    }
    list.forEach((item, index) => {
      const tr = h("tr");
      for (const column of columns) {
        let value = column.render ? column.render(item, index) : item[column.key];
        const missing = isEmptyValue(value);
        if (missing) {
          value = h("span", { class: "dim" }, DASH);
        }
        tr.append(h("td", {
          "data-align": column.align, "data-mono": column.mono ? "" : null, "data-nowrap": column.nowrap ? "" : null,
        }, value));
      }
      if (typeof onRowClick === "function") {
        tr.classList.add("is-clickable");
        tr.tabIndex = 0;
        const go = (event) => {
          if (event.target.closest("button, a, input, label, [role='switch']")) {
            return;
          }
          try {
            const result = onRowClick(item, event);
            if (result && typeof result.then === "function") {
              result.then(null, report);
            }
          } catch (err) {
            report(err);
          }
        };
        tr.addEventListener("click", go);
        tr.addEventListener("keydown", (event) => {
          if (event.key === "Enter" && event.target === tr) {
            go(event);
          }
        });
      }
      tbody.append(tr);
    });
  }

  render();
  wrap.setRows = (next) => {
    data = (next || []).slice();
    render();
  };
  wrap.table = tbl;
  return wrap;
}

// ------------------------------------------------------------------ dialogs

/**
 * A modal dialog (<dialog>, focus kept inside, Esc and a click outside close it unless `dismissible` is false).
 * actions: [{ label, kind, icon, value, onClick, autofocus }] — onClick may return a promise (the button spins) or
 * false (the dialog stays open). open() shows it and resolves with the `value` of the action that closed it
 * (undefined for Esc). modal({ title, icon, tone: "bad"|"warn", body, actions, size: "s"|"l"|"xl", dismissible,
 * class }) -> { el, body, open(), close(value) }. The dialog is put on <body>, outside the page's .page-<id>: a page
 * that styles its dialogs gives them a class of its own (`class: "page-mods-dialog"`) and scopes its CSS by it.
 */
export function modal({ title, icon: iconName, tone, body, actions = [], size, dismissible = true,
  class: cls } = {}) {
  const titleId = uid("modal");
  const dialog = h("dialog", { class: ["modal", size && `modal--${size}`, cls], "aria-labelledby": titleId });
  const bodyEl = h("div", { class: "modal__body" });
  if (typeof body === "string") {
    for (const part of body.split(/\n{2,}/)) {
      bodyEl.append(h("p", {}, part));
    }
  } else {
    append(bodyEl, body);
  }
  dialog.append(h("div", { class: "modal__header" },
    iconName ? h("div", { class: "modal__icon", "data-tone": tone }, icon(iconName)) : null,
    h("h2", { class: "modal__title", id: titleId }, title)), bodyEl);
  let settled = false;
  let opener = null;
  let resolve;
  const result = new Promise((done) => {
    resolve = done;
  });

  function close(value) {
    if (settled) {
      return;
    }
    settled = true;
    if (dialog.open) {
      dialog.close();
    }
    dialog.remove();
    if (opener && opener.isConnected && typeof opener.focus === "function") {
      opener.focus();
    }
    resolve(value);
  }

  if (actions.length) {
    const footer = h("div", { class: "modal__footer" });
    for (const action of actions) {
      const btn = button({
        label: action.label, icon: action.icon, kind: action.kind || "secondary",
        onClick: async () => {
          if (typeof action.onClick === "function") {
            const answer = await action.onClick();
            if (answer === false) {
              return;
            }
          }
          close(action.value);
        },
      });
      if (action.autofocus) {
        btn.autofocus = true;
      }
      footer.append(btn);
    }
    dialog.append(footer);
  }
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    if (dismissible) {
      close(undefined);
    }
  });
  dialog.addEventListener("close", () => close(undefined));
  let downOnBackdrop = false;
  dialog.addEventListener("pointerdown", (event) => {
    downOnBackdrop = event.target === dialog;
  });
  dialog.addEventListener("click", (event) => {
    if (dismissible && downOnBackdrop && event.target === dialog) {
      const r = dialog.getBoundingClientRect();
      const inside = event.clientX >= r.left && event.clientX <= r.right && event.clientY >= r.top
        && event.clientY <= r.bottom;
      if (!inside) {
        close(undefined);
      }
    }
    downOnBackdrop = false;
  });
  return {
    el: dialog,
    body: bodyEl,
    open() {
      if (!settled && !dialog.open) {
        opener = document.activeElement;
        document.body.append(dialog);
        dialog.showModal();
        document.dispatchEvent(new CustomEvent("cognac:layer"));
      }
      return result;
    },
    close,
    result,
  };
}

/**
 * Asks before doing something: resolves true when the user confirmed. With `danger` the confirm button is red and
 * the focus starts on Cancel. items: lines shown as a list under the text (what will be deleted, moved, ...).
 * confirm({ title, text, items, danger, confirmLabel, cancelLabel, icon })
 */
export async function confirm({ title = t("Confirm the action"), text: textValue, items, danger = false,
  confirmLabel = t("Resume"), cancelLabel = t("Cancel", 1), icon: iconName } = {}) {
  const body = [];
  if (typeof textValue === "string") {
    for (const part of textValue.split(/\n{2,}/)) {
      body.push(h("p", {}, part));
    }
  } else if (textValue) {
    body.push(textValue);
  }
  if (items && items.length) {
    body.push(h("ul", { class: "stack", style: { gap: "var(--s-1)" } },
      items.map((item) => h("li", { class: "mono selectable" }, item))));
  }
  const dialog = modal({
    title, icon: iconName || (danger ? "alert" : "help"), tone: danger ? "bad" : null, body,
    actions: [
      { label: cancelLabel, kind: "ghost", value: false, autofocus: danger },
      { label: confirmLabel, kind: danger ? "danger-solid" : "primary", value: true, autofocus: !danger },
    ],
  });
  return (await dialog.open()) === true;
}

/**
 * Tabs (role="tablist"; the arrows move between them). items: [{ id, label, icon, badge, render(panel) }]: a panel is
 * rendered the first time it is shown (render may append to `panel` or return a node).
 * tabs({ items, value, onChange(id), ariaLabel }) -> el; el.select(id), el.getValue(), el.panel(id).
 */
export function tabs({ items = [], value, onChange, ariaLabel } = {}) {
  const list = h("div", { class: "tabs__list", role: "tablist", "aria-label": ariaLabel });
  const root = h("div", { class: "tabs" }, list);
  let current = null;
  const entries = items.map((item) => {
    const tabId = uid("tab");
    const panelId = uid("tabpanel");
    const tab = h("button", {
      type: "button", class: "tabs__tab", role: "tab", id: tabId, "aria-selected": "false", "aria-controls": panelId,
      tabindex: "-1",
    }, item.icon ? icon(item.icon) : null, h("span", {}, item.label), item.badge || null);
    const panel = h("div", { class: "tabs__panel", role: "tabpanel", id: panelId, "aria-labelledby": tabId,
      tabindex: "0", hidden: true });
    tab.addEventListener("click", () => choose(item.id, false, true));
    list.append(tab);
    root.append(panel);
    return { item, tab, panel, rendered: false };
  });

  function choose(id, focus, user) {
    const entry = entries.find((e) => e.item.id === id) || entries[0];
    if (!entry) {
      return;
    }
    if (!entry.rendered) {
      entry.rendered = true;
      try {
        const out = typeof entry.item.render === "function" ? entry.item.render(entry.panel) : entry.item.content;
        if (out instanceof Node) {
          entry.panel.append(out);
        }
      } catch (err) {
        entry.panel.append(banner({ kind: "bad", title: t("The tab did not open"), text: String(err && err.message || err) }));
        report(err);
      }
    }
    for (const e of entries) {
      const on = e === entry;
      e.tab.setAttribute("aria-selected", on ? "true" : "false");
      e.tab.tabIndex = on ? 0 : -1;
      e.panel.hidden = !on;
    }
    if (focus) {
      entry.tab.focus();
    }
    const changed = current !== entry.item.id;
    current = entry.item.id;
    if (user && changed && typeof onChange === "function") {
      onChange(current);
    }
  }

  list.addEventListener("keydown", (event) => {
    const index = entries.findIndex((e) => e.item.id === current);
    let next = null;
    if (event.key === "ArrowRight") {
      next = (index + 1) % entries.length;
    } else if (event.key === "ArrowLeft") {
      next = (index - 1 + entries.length) % entries.length;
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = entries.length - 1;
    }
    if (next !== null && entries[next]) {
      event.preventDefault();
      choose(entries[next].item.id, true, true);
    }
  });

  choose(value !== undefined ? value : (items[0] && items[0].id), false, false);
  root.select = (id) => choose(id, false, false);
  root.getValue = () => current;
  root.panel = (id) => {
    const entry = entries.find((e) => e.item.id === id);
    return entry ? entry.panel : null;
  };
  return root;
}

// ------------------------------------------------------------------ charts

const COLOR_TOKENS = {
  accent: "--accent", ok: "--ok", warn: "--warn", bad: "--bad", info: "--info", "grad-a": "--grad-a",
  "grad-b": "--grad-b", "grad-c": "--grad-c", text: "--text", "text-2": "--text-2", "text-3": "--text-3",
  "brand-a": "--brand-a", "brand-b": "--brand-b", "brand-c": "--brand-c",
};

/** A colour for a canvas: a token name ("accent", "ok", "grad-a", ...), "--a-custom-property", "var(--x)" or any CSS
 *  colour. */
export function cssColor(value, fallback = "#f59e3b") {
  let name = value;
  if (typeof name === "string" && COLOR_TOKENS[name]) {
    name = COLOR_TOKENS[name];
  }
  if (typeof name === "string") {
    const match = /^var\((--[\w-]+)\)$/.exec(name.trim());
    if (match) {
      name = match[1];
    }
    if (name.startsWith("--")) {
      const found = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
      return found || fallback;
    }
    return name || fallback;
  }
  return fallback;
}

function niceStep(range, count) {
  const raw = range / Math.max(1, count);
  const power = 10 ** Math.floor(Math.log10(raw));
  const unit = raw / power;
  const pick = unit <= 1 ? 1 : unit <= 2 ? 2 : unit <= 2.5 ? 2.5 : unit <= 5 ? 5 : 10;
  return pick * power;
}

/**
 * Draws lines over time on a <canvas> and keeps them drawn (resizes, high-DPI, a hover readout).
 * options: series [{ name, color, points: [[t, v], ...], fill (default true for the first), width }] (v may be null:
 * a gap), yMin, yMax (default: 0 and a round number over the highest value), unit (written after values),
 * xMin, xMax, xSpan (show the last xSpan of t), formatX(t) (default: a time of day when t is Unix seconds),
 * formatY(v), label (what the chart is, for a screen reader), emptyText.
 * lineChart(canvas, options) -> { update(options), draw(), destroy() }
 */
export function lineChart(canvas, options = {}) {
  let opts = { ...options };
  let hover = null;
  let frame = 0;
  const g = canvas.getContext("2d");
  canvas.setAttribute("role", "img");

  function schedule() {
    if (!frame) {
      frame = requestAnimationFrame(() => {
        frame = 0;
        draw();
      });
    }
  }

  function draw() {
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (!g || !width || !height) {
      return;
    }
    const dpr = window.devicePixelRatio || 1;
    const pw = Math.round(width * dpr);
    const ph = Math.round(height * dpr);
    if (canvas.width !== pw || canvas.height !== ph) {
      canvas.width = pw;
      canvas.height = ph;
    }
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, width, height);
    const style = getComputedStyle(document.documentElement);
    const fontNum = style.getPropertyValue("--font-num").trim() || "sans-serif";
    const fontBody = style.getPropertyValue("--font-body").trim() || "sans-serif";
    const lineColor = "rgba(255,255,255,0.08)";
    const labelColor = cssColor("text-3", "#968a7e");
    const series = (opts.series || []).filter((s) => s && Array.isArray(s.points));
    const unit = opts.unit ? ` ${opts.unit}` : "";
    const values = [];
    const times = [];
    for (const s of series) {
      for (const point of s.points) {
        if (Array.isArray(point) && Number.isFinite(point[0])) {
          times.push(point[0]);
          if (Number.isFinite(point[1])) {
            values.push(point[1]);
          }
        }
      }
    }
    const label = opts.label || series.map((s) => s.name).filter(Boolean).join(", ") || t("Chart");
    if (!values.length) {
      g.fillStyle = labelColor;
      g.font = `400 13px ${fontBody}`;
      g.textAlign = "center";
      g.textBaseline = "middle";
      g.fillText(opts.emptyText || t("No data yet"), width / 2, height / 2);
      canvas.setAttribute("aria-label", t`${label}: no data yet`);
      return;
    }
    let yMin = Number.isFinite(opts.yMin) ? opts.yMin : Math.min(0, ...values);
    let yMax = Number.isFinite(opts.yMax) ? opts.yMax : Math.max(...values);
    if (!Number.isFinite(opts.yMax)) {
      const stepGuess = niceStep(Math.max(yMax - yMin, 1e-9) * 1.1, 4);
      yMax = Math.ceil((yMax * 1.05) / stepGuess) * stepGuess || yMin + 1;
    }
    if (yMax <= yMin) {
      yMax = yMin + 1;
    }
    let xMax = Number.isFinite(opts.xMax) ? opts.xMax : Math.max(...times);
    let xMin = Number.isFinite(opts.xMin) ? opts.xMin : Math.min(...times);
    if (Number.isFinite(opts.xSpan)) {
      xMin = xMax - opts.xSpan;
    }
    if (xMax <= xMin) {
      xMax = xMin + 1;
    }
    const step = niceStep(yMax - yMin, 4);
    const digits = step < 1 ? Math.min(3, Math.ceil(-Math.log10(step))) : 0;
    const formatY = opts.formatY || ((v) => formatNum(v, digits));
    const formatX = opts.formatX || ((t) => (Math.abs(t) > 1e9 ? formatTime(t) : formatNum(t)));
    g.font = `600 11px ${fontNum}`;
    const ticks = [];
    for (let v = Math.ceil(yMin / step) * step; v <= yMax + step * 1e-6; v += step) {
      ticks.push(v);
    }
    const left = Math.ceil(Math.max(...ticks.map((v) => g.measureText(formatY(v)).width))) + 12;
    const right = 10;
    const top = 8;
    const bottom = 22;
    const plotW = Math.max(10, width - left - right);
    const plotH = Math.max(10, height - top - bottom);
    const xOf = (t) => left + ((t - xMin) / (xMax - xMin)) * plotW;
    const yOf = (v) => top + (1 - (v - yMin) / (yMax - yMin)) * plotH;

    g.lineWidth = 1;
    g.strokeStyle = lineColor;
    g.fillStyle = labelColor;
    g.textAlign = "right";
    g.textBaseline = "middle";
    for (const v of ticks) {
      const y = Math.round(yOf(v)) + 0.5;
      g.beginPath();
      g.moveTo(left, y);
      g.lineTo(left + plotW, y);
      g.stroke();
      g.fillText(formatY(v), left - 8, y);
    }
    g.textBaseline = "top";
    const xTicks = width < 360 ? 2 : 4;
    for (let i = 0; i <= xTicks; i += 1) {
      const t = xMin + ((xMax - xMin) * i) / xTicks;
      g.textAlign = i === 0 ? "left" : i === xTicks ? "right" : "center";
      g.fillText(formatX(t), xOf(t), top + plotH + 6);
    }

    g.save();
    g.beginPath();
    g.rect(left, top - 2, plotW, plotH + 4);
    g.clip();
    series.forEach((s, index) => {
      const color = cssColor(s.color || (index === 0 ? "accent" : "info"));
      const visible = s.points.filter((p) => Array.isArray(p) && Number.isFinite(p[0]));
      const runs = [];
      let runNow = [];
      for (const [t, v] of visible) {
        if (Number.isFinite(v)) {
          runNow.push([xOf(t), yOf(v)]);
        } else if (runNow.length) {
          runs.push(runNow);
          runNow = [];
        }
      }
      if (runNow.length) {
        runs.push(runNow);
      }
      const fill = s.fill !== undefined ? s.fill : index === 0;
      for (const run of runs) {
        if (fill && run.length > 1) {
          g.beginPath();
          g.moveTo(run[0][0], yOf(Math.max(yMin, 0)));
          for (const [x, y] of run) {
            g.lineTo(x, y);
          }
          g.lineTo(run[run.length - 1][0], yOf(Math.max(yMin, 0)));
          g.closePath();
          g.globalAlpha = 0.13;
          g.fillStyle = color;
          g.fill();
          g.globalAlpha = 1;
        }
        g.beginPath();
        run.forEach(([x, y], i) => (i ? g.lineTo(x, y) : g.moveTo(x, y)));
        if (run.length === 1) {
          g.arc(run[0][0], run[0][1], 1.5, 0, Math.PI * 2);
        }
        g.lineWidth = s.width || 2;
        g.lineJoin = "round";
        g.lineCap = "round";
        g.strokeStyle = color;
        g.stroke();
      }
    });
    g.restore();

    const lastWords = series.map((s) => {
      const last = [...s.points].reverse().find((p) => Array.isArray(p) && Number.isFinite(p[1]));
      return last ? `${s.name || ""} ${formatY(last[1])}${unit}`.trim() : null;
    }).filter(Boolean);
    canvas.setAttribute("aria-label", `${label}${lastWords.length ? t`: last value ${lastWords.join(", ")}` : ""}`);

    if (hover && hover.x >= left && hover.x <= left + plotW) {
      const t = xMin + ((hover.x - left) / plotW) * (xMax - xMin);
      const rows = [];
      let snapT = null;
      for (const [index, s] of series.entries()) {
        let best = null;
        for (const p of s.points) {
          if (Array.isArray(p) && Number.isFinite(p[0]) && Number.isFinite(p[1])
              && (best === null || Math.abs(p[0] - t) < Math.abs(best[0] - t))) {
            best = p;
          }
        }
        if (best) {
          snapT = snapT === null ? best[0] : snapT;
          rows.push({ name: s.name || "", value: best[1], t: best[0],
            color: cssColor(s.color || (index === 0 ? "accent" : "info")) });
        }
      }
      if (rows.length) {
        const x = Math.round(xOf(snapT)) + 0.5;
        g.strokeStyle = "rgba(255,255,255,0.28)";
        g.lineWidth = 1;
        g.beginPath();
        g.moveTo(x, top);
        g.lineTo(x, top + plotH);
        g.stroke();
        for (const r of rows) {
          g.beginPath();
          g.arc(xOf(r.t), yOf(r.value), 3.5, 0, Math.PI * 2);
          g.fillStyle = r.color;
          g.fill();
        }
        const lines = [formatX(snapT), ...rows.map((r) => `${r.name ? `${r.name}: ` : ""}${formatY(r.value)}${unit}`)];
        g.font = `400 12px ${fontBody}`;
        const boxW = Math.ceil(Math.max(...lines.map((l) => g.measureText(l).width))) + 20;
        const boxH = lines.length * 17 + 12;
        let bx = x + 12;
        if (bx + boxW > width - 4) {
          bx = x - 12 - boxW;
        }
        const by = top + 4;
        g.fillStyle = cssColor("--panel-solid", "#1c1815");
        g.strokeStyle = "rgba(255,255,255,0.16)";
        g.beginPath();
        if (g.roundRect) {
          g.roundRect(bx + 0.5, by + 0.5, boxW, boxH, 8);
        } else {
          g.rect(bx + 0.5, by + 0.5, boxW, boxH);
        }
        g.fill();
        g.stroke();
        g.textAlign = "left";
        g.textBaseline = "top";
        lines.forEach((l, i) => {
          g.fillStyle = i === 0 ? labelColor : (rows[i - 1] ? rows[i - 1].color : "#fff");
          g.fillText(l, bx + 10, by + 7 + i * 17);
        });
      }
    }
  }

  const onMove = (event) => {
    const r = canvas.getBoundingClientRect();
    hover = { x: event.clientX - r.left, y: event.clientY - r.top };
    schedule();
  };
  const onLeave = () => {
    hover = null;
    schedule();
  };
  canvas.addEventListener("pointermove", onMove);
  canvas.addEventListener("pointerleave", onLeave);
  const observer = typeof ResizeObserver === "function" ? new ResizeObserver(schedule) : null;
  if (observer) {
    observer.observe(canvas);
  }
  schedule();
  return {
    update(next = {}) {
      opts = { ...opts, ...next };
      schedule();
    },
    draw: schedule,
    destroy() {
      if (observer) {
        observer.disconnect();
      }
      if (frame) {
        cancelAnimationFrame(frame);
        frame = 0;
      }
      canvas.removeEventListener("pointermove", onMove);
      canvas.removeEventListener("pointerleave", onLeave);
    },
  };
}

/**
 * A chart with its legend: chart({ series, height: "14rem", legend: true, ...lineChart options }) -> el, with
 * el.update(options) and el.destroy() (call it in the page's cleanup).
 */
export function chart({ height, legend = true, ...options } = {}) {
  const canvas = h("canvas", { class: "chart__canvas", style: { height } });
  const legendEl = h("div", { class: "chart__legend" });
  const root = h("div", { class: "chart" }, legend ? legendEl : null, canvas);
  let current = { ...options };
  const drawn = lineChart(canvas, current);
  function paintLegend() {
    legendEl.replaceChildren();
    (current.series || []).forEach((s, index) => {
      if (!s || !s.name) {
        return;
      }
      const key = h("span", { class: "chart__key" }, h("span", { class: "chart__swatch", "aria-hidden": "true" }),
        h("span", {}, s.name));
      key.firstChild.style.color = cssColor(s.color || (index === 0 ? "accent" : "info"));
      legendEl.append(key);
    });
  }
  paintLegend();
  root.update = (next = {}) => {
    current = { ...current, ...next };
    if (next.series) {
      paintLegend();
    }
    drawn.update(next);
  };
  root.destroy = () => drawn.destroy();
  root.canvas = canvas;
  return root;
}
