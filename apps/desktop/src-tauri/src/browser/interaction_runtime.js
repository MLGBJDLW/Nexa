(() => {
  if (window.__NEXA_BROWSER_RUNTIME__) return;
  let pointerAppearance = __NEXA_POINTER_APPEARANCE__;
  // These are independent WebViews, so application chrome styles do not reach
  // their documents. Keep native drag targets visible without changing any
  // page-owned overflow rules (including modal and nested-scroll locks).
  const scrollbarCss = `
    :root, body { scrollbar-width: auto !important; scrollbar-color: auto !important; }
    :root::-webkit-scrollbar, body::-webkit-scrollbar {
      display: block !important; width: 12px !important; height: 12px !important;
    }
    :root::-webkit-scrollbar-track, body::-webkit-scrollbar-track {
      background: rgba(128, 128, 128, .12) !important;
    }
    :root::-webkit-scrollbar-thumb, body::-webkit-scrollbar-thumb {
      background: rgba(128, 128, 128, .65) !important;
      background-clip: padding-box !important; border: 2px solid transparent !important;
      border-radius: 6px !important; min-width: 24px !important; min-height: 24px !important;
    }
    :root::-webkit-scrollbar-thumb:hover, body::-webkit-scrollbar-thumb:hover {
      background-color: rgba(128, 128, 128, .9) !important;
    }
  `;
  try {
    // A constructed sheet also works on documents that disallow inline styles.
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(scrollbarCss);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  } catch (_) {
    const install = () => {
      const style = document.createElement('style');
      style.textContent = scrollbarCss;
      (document.head || document.documentElement).append(style);
    };
    if (document.documentElement) install();
    else document.addEventListener('DOMContentLoaded', install, { once: true });
  }
  const viewportGeometry = () => ({
    width: innerWidth, height: innerHeight, deviceScaleFactor: devicePixelRatio,
    visualScale: window.visualViewport?.scale ?? 1,
    visualOffsetX: window.visualViewport?.offsetLeft ?? 0,
    visualOffsetY: window.visualViewport?.offsetTop ?? 0,
  });
  const runtime = {
    refs: new Map(),
    refIds: new WeakMap(),
    nextRefId: 0,
    userEpoch: 0,
    synthetic: false,
    pickMode: null,
    pendingArtifact: null,
    overlay: null,
    regionStart: null,
    observationOptions: { query: '', offset: 0, textQuery: null },
    geometryIds: new WeakMap(),
    nextGeometryId: 0,
  };
  let navigationGeneration = 0;
  const watchedDocuments = new WeakSet();
  const watchNavigation = (ownerDocument) => {
    const view = ownerDocument.defaultView;
    if (!view || watchedDocuments.has(ownerDocument)) return;
    watchedDocuments.add(ownerDocument);
    const invalidate = () => {
      navigationGeneration++;
      coordinateGrid = null;
      runtime.refs.clear();
      runtime.refIds = new WeakMap();
      // A settled cursor holds no target reference and can remain parked
      // through an in-document route change. Pending gestures still expire.
      if (!presentation?.finished || presentation.guide) {
        if (presentation) cancelPresentation(presentation.id);
        lastCursorPoint = null;
      }
    };
    if (view.navigation?.currentEntry) {
      view.navigation.addEventListener('currententrychange', invalidate);
    } else {
      // Older WebViews emit no event for successful pushState/replaceState.
      const history = view.History.prototype;
      for (const method of ['pushState', 'replaceState']) {
        const original = history[method];
        history[method] = function (...args) {
          const result = Reflect.apply(original, this, args);
          invalidate();
          return result;
        };
      }
      view.addEventListener('popstate', invalidate);
      view.addEventListener('hashchange', invalidate);
    }
  };

  const labelledByText = (el) => (el.getAttribute?.('aria-labelledby') || '').split(/\s+/).filter(Boolean).map(id => {
    const label = el.getRootNode().getElementById?.(id) || el.ownerDocument.getElementById(id);
    return label?.textContent || '';
  }).join(' ').replace(/\s+/g, ' ').trim();
  const textOf = (el) => String(
    labelledByText(el) || el.getAttribute?.('aria-label') || Array.from(el.labels || []).map(label => label.innerText).join(' ') || el.innerText || el.getAttribute?.('alt') || (['button','submit','reset'].includes(el.type) ? el.value : '') || el.getAttribute?.('placeholder') || el.getAttribute?.('title') || el.getAttribute?.('name') || ''
  ).trim().slice(0, 240);
  // Match complete tokens, including section/shipping prefixes. Do not read
  // field contents to decide whether a visual observation is safe to share.
  const formField = el => /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || el.isContentEditable ||
    /^(textbox|combobox|spinbutton)$/.test(el.getAttribute?.('role') || '');
  const privateControl = el => {
    if (el.type === 'password' || /(?:^|\s)(?:current-password|new-password|one-time-code|cc-[a-z-]+)(?=\s|$)/i.test(el.getAttribute?.('autocomplete') || '')) return true;
    if (!formField(el)) return false;
    const names = ['name','id','aria-label','placeholder','data-field','title'].map(key => el.getAttribute?.(key) || '');
    for (const label of Array.from(el.labels || []).slice(0,4)) names.push((label.textContent || '').slice(0,120));
    return names.some(name => /(?:password|passcode|passphrase|cardnumber|creditcard|ccnumber|cccsc|ccexp|securitycode|cvv|cvc|onetimecode|银行卡|信用卡|卡号|验证码|安全码|密码|口令|パスワード|비밀번호|passwort|contraseña|motdepasse|пароль)/iu.test(name.slice(0,200).replace(/[\s_.-]+/g,'')));
  };
  const valueOf = (el) => {
    if (el.tagName === 'INPUT' && ['password', 'hidden', 'file', 'checkbox', 'radio', 'button', 'submit', 'reset', 'image'].includes(el.type)) return null;
    if (privateControl(el)) return null;
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') return String(el.value);
    if (el.isContentEditable) return el.innerText || '';
    return null;
  };
  const roleOf = (el) => el.getAttribute?.('role') || (el.tagName === 'INPUT' && ({ checkbox: 'checkbox', radio: 'radio', range: 'slider', button: 'button', submit: 'button', reset: 'button' }[el.type])) || ({
    A: 'link', BUTTON: 'button', INPUT: 'textbox', TEXTAREA: 'textbox', SELECT: 'combobox', SUMMARY: 'button'
  }[el.tagName] || '');
  const composedParent = (element) => element.assignedSlot || element.parentElement || element.getRootNode?.().host;
  const deepElementFromPoint = (root, x, y) => {
    // Start at the document so a page-level overlay still blocks the target.
    // Querying only the target's shadow root would bypass that occlusion check.
    let hit = root.elementFromPoint(x, y);
    while (hit?.shadowRoot) {
      const inner = hit.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === hit) break;
      hit = inner;
    }
    return hit;
  };
  const deepActiveElement = (root) => {
    let active = root.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    return active;
  };
  const composedContains = (target, node) => {
    for (let current = node; current; current = composedParent(current)) {
      if (current === target) return true;
    }
    return false;
  };
  const enabledOf = (el) => {
    if (el.matches?.(':disabled') || el.getAttribute?.('aria-disabled') === 'true') return false;
    for (let ancestor = el; ancestor; ancestor = composedParent(ancestor)) {
      if (ancestor.hasAttribute?.('inert')) return false;
    }
    return true;
  };
  const checkedOf = (el) => {
    if (el.tagName === 'INPUT' && ['checkbox', 'radio'].includes(el.type)) return el.indeterminate ? 'mixed' : Boolean(el.checked);
    if (['checkbox', 'radio', 'switch'].includes(roleOf(el))) {
      const checked = el.getAttribute('aria-checked');
      if (checked === 'mixed') return 'mixed';
      if (checked === 'true' || checked === 'false') return checked === 'true';
    }
    return null;
  };
  // Toggle state must come from this button's explicit ARIA value. A
  // changed page, focus, CSS class or checkbox state is not a button state.
  const pressedAttribute = (el) => {
    if (roleOf(el) !== 'button') return undefined;
    const state = el.getAttribute('aria-pressed');
    return state === 'true' ? true : state === 'false' ? false : undefined;
  };
  const checkedStateMatches = (el, input) => {
    if (typeof input.checked !== 'boolean') throw new Error('set_checked requires a boolean checked state');
    if (!el || !enabledOf(el)) throw new Error('set_checked requires an enabled target');
    const state = checkedOf(el);
    if (state === null) throw new Error('set_checked requires a checkbox, radio or switch with an observable checked state');
    if (roleOf(el) === 'radio' && !input.checked) throw new Error('Select a different radio option instead of clearing a radio');
    return state === input.checked;
  };
  const requestedSelectOptions = (el, input) => {
    if (!el || el.tagName !== 'SELECT' || !enabledOf(el)) throw new Error('select requires an enabled select element');
    if (input.values != null && input.value != null) throw new Error('Use value or values, not both');
    const values = input.values != null ? input.values : typeof input.value === 'string' ? [input.value] : null;
    if (!Array.isArray(values) || values.length > 100 || values.some(value => typeof value !== 'string' || value.length > 512) || new Set(values).size !== values.length) throw new Error('select requires up to 100 unique option values');
    if (!el.multiple && values.length !== 1) throw new Error('A single-select requires exactly one value');
    return values.map(value => {
      const option = Array.from(el.options).find(option => option.value === value);
      if (!option || option.matches(':disabled')) throw new Error('Requested select option is missing or disabled');
      return option;
    });
  };
  const cssPath = (el) => {
    const parts = [];
    let current = el;
    while (current?.nodeType === 1 && parts.length < 6) {
      let part = current.tagName.toLowerCase();
      if (current.id) { part += `#${CSS.escape(current.id)}`; parts.unshift(part); break; }
      const parent = current.parentElement;
      if (parent) {
        const siblings = Array.from(parent.children).filter((item) => item.tagName === current.tagName);
        if (siblings.length > 1) part += `:nth-of-type(${siblings.indexOf(current) + 1})`;
      }
      parts.unshift(part);
      current = parent;
    }
    return parts.join(' > ');
  };
  const roots = (visitElement) => {
    const result = [document];
    const visit = (root) => {
      if (root.nodeType === Node.DOCUMENT_NODE) watchNavigation(root);
      for (const element of root.querySelectorAll?.('*') || []) {
        visitElement?.(element);
        if (element.shadowRoot) { result.push(element.shadowRoot); visit(element.shadowRoot); }
        if (element.tagName === 'IFRAME') {
          try { if (element.contentDocument) { result.push(element.contentDocument); visit(element.contentDocument); } } catch (_) {}
        }
      }
    };
    visit(document);
    return result;
  };
  const isObservable = (element) => {
    if (String(element.tagName || '').toUpperCase() === 'INPUT' && String(element.type || '').toLowerCase() === 'hidden') return false;
    const rect = element.getBoundingClientRect();
    const style = getComputedStyle(element);
    return rect.width > 0 && rect.height > 0 && style.display !== 'none' && style.visibility !== 'hidden';
  };
  const interactiveSelector = __NEXA_INTERACTIVE_SELECTOR__;
  const interactiveElements = (rootList = roots()) => {
    const seen = new Set();
    const elements = [];
    for (const root of rootList) {
      for (const element of root.querySelectorAll?.(interactiveSelector) || []) {
        if (!seen.has(element) && (isObservable(element) || (element.tagName === 'INPUT' && element.type === 'file'))) { seen.add(element); elements.push(element); }
      }
    }
    return elements;
  };
  const dragDestinationElements = (rootList = roots()) => {
    const selector = '[draggable="true"],[ondrop],[ondragover],[data-dropzone],[data-drop-zone],[class*="drop" i],[id*="drop" i]';
    const elements = [];
    for (const root of rootList) {
      for (const element of root.querySelectorAll?.(selector) || []) {
        if (isObservable(element)) elements.push(element);
      }
    }
    return elements;
  };
  const matchingElements = (rootList = roots(), filter = runtime.observationOptions.query) => {
    const seen = new Set();
    const query = filter.toLowerCase();
    return [...interactiveElements(rootList), ...dragDestinationElements(rootList)].filter((element) => {
      if (seen.has(element)) return false;
      seen.add(element);
      return !query || `${textOf(element)} ${roleOf(element)} ${element.tagName.toLowerCase()}`.toLowerCase().includes(query);
    }).map((element, index) => {
      const rect = viewportBoundsOf(element);
      const inViewport = rect.width > 0 && rect.height > 0 && rect.x < innerWidth && rect.y < innerHeight && rect.x + rect.width > 0 && rect.y + rect.height > 0;
      return { element, index, inViewport };
    }).sort((a, b) => Number(b.inViewport) - Number(a.inViewport) || a.index - b.index).map(item => item.element);
  };
  const observableElements = () => matchingElements().slice(runtime.observationOptions.offset, runtime.observationOptions.offset + 300);
  const navigationTargetOf = (el) => {
    if (el.href) return el.href;
    const tag = String(el.tagName || '').toUpperCase();
    const type = String(el.type || (tag === 'BUTTON' ? 'submit' : '')).toLowerCase();
    const submitter = (tag === 'BUTTON' && type === 'submit') || (tag === 'INPUT' && (type === 'submit' || type === 'image'));
    const implicitSubmitInput = tag === 'INPUT' && !['button', 'reset', 'file', 'checkbox', 'radio'].includes(type);
    if ((!submitter && !implicitSubmitInput) || !el.form) return null;
    try {
      const ownerDocument = el.ownerDocument || document;
      const fallbackUrl = ownerDocument.location?.href || location.href;
      return new URL(el.getAttribute?.('formaction') || el.form.getAttribute?.('action') || fallbackUrl, ownerDocument.baseURI).href;
    } catch (_) { return null; }
  };
  const frameCoordinateTransform = (frame, strict = true) => {
    if (strict) for (let ancestor = frame; ancestor; ancestor = composedParent(ancestor)) {
      const style = getComputedStyle(ancestor);
      const matrix = new DOMMatrixReadOnly(style.transform === 'none' ? undefined : style.transform);
      const scale = style.scale === 'none' ? [1] : style.scale.split(/\s+/).map(Number);
      if (!matrix.is2D || Math.abs(matrix.b) > 0.000001 || Math.abs(matrix.c) > 0.000001
        || matrix.a <= 0 || matrix.d <= 0 || style.perspective !== 'none'
        || !['none', '0deg'].includes(style.rotate) || scale.some(value => !Number.isFinite(value) || value <= 0)) {
        throw new Error('Trusted browser input cannot map a rotated, skewed, mirrored or perspective iframe; use an untransformed frame');
      }
    }
    const style = getComputedStyle(frame);
    const px = name => Number.parseFloat(style[name]) || 0;
    const borderLeft = px('borderLeftWidth'), borderTop = px('borderTopWidth');
    const paddingLeft = px('paddingLeft'), paddingTop = px('paddingTop');
    const width = px('width') + (style.boxSizing === 'border-box' ? 0 : borderLeft + px('borderRightWidth') + paddingLeft + px('paddingRight'));
    const height = px('height') + (style.boxSizing === 'border-box' ? 0 : borderTop + px('borderBottomWidth') + paddingTop + px('paddingBottom'));
    const rect = frame.getBoundingClientRect();
    const scaleX = width > 0 ? rect.width / width : 1, scaleY = height > 0 ? rect.height / height : 1;
    if (strict && (!Number.isFinite(scaleX) || !Number.isFinite(scaleY) || scaleX <= 0 || scaleY <= 0)) throw new Error('Browser iframe has no usable coordinate transform');
    return { x: rect.x + (borderLeft + paddingLeft) * scaleX, y: rect.y + (borderTop + paddingTop) * scaleY, scaleX, scaleY };
  };
  const viewportBoundsOf = (el, strict = false, rect = el.getBoundingClientRect()) => {
    let { x, y, width, height } = rect;
    let ownerWindow = el.ownerDocument?.defaultView;
    while (ownerWindow && ownerWindow !== window.top) {
      try {
        const frame = ownerWindow.frameElement;
        if (!frame) break;
        const transform = frameCoordinateTransform(frame, strict);
        x = transform.x + x * transform.scaleX;
        y = transform.y + y * transform.scaleY;
        width *= transform.scaleX;
        height *= transform.scaleY;
        ownerWindow = frame.ownerDocument?.defaultView;
      } catch (error) { if (strict) throw error; break; }
    }
    return { x, y, width, height };
  };
  const pointInOwnerDocument = (element, point) => {
    const transforms = [];
    for (let ownerWindow = element.ownerDocument.defaultView; ownerWindow && ownerWindow !== window.top;) {
      const frame = ownerWindow.frameElement;
      if (!frame) throw new Error('Browser iframe coordinate ancestry is unavailable');
      transforms.push({ ...frameCoordinateTransform(frame), frame });
      ownerWindow = frame.ownerDocument.defaultView;
    }
    let { x, y } = point;
    for (const transform of transforms.reverse()) {
      if (deepElementFromPoint(transform.frame.ownerDocument, x, y) !== transform.frame) {
        throw new Error('Browser frame target is covered by another element');
      }
      x = (x - transform.x) / transform.scaleX;
      y = (y - transform.y) / transform.scaleY;
    }
    return { x, y };
  };
  const pressedOf = (el, bounds) => {
    const state = pressedAttribute(el);
    if (state === undefined) return undefined;
    // A DOM flag behind a modal is not a visible result. Never scroll,
    // focus or move an overlay just to make an observation pass.
    try {
      const owner = el.ownerDocument;
      const visibility = { opacityProperty: true, visibilityProperty: true };
      if (!el.isConnected || !owner?.defaultView || bounds.width <= 0 || bounds.height <= 0
          || el.checkVisibility?.(visibility) === false) return undefined;
      for (let win = owner.defaultView; win !== window.top; ) {
        const frame = win.frameElement;
        if (!frame?.isConnected || frame.checkVisibility?.(visibility) === false) return undefined;
        win = frame.ownerDocument.defaultView;
      }
      const center = viewportPoint({ x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 });
      // Strict conversion checks each containing frame for a covering hit.
      const local = pointInOwnerDocument(el, center);
      const hit = deepElementFromPoint(owner, local.x, local.y);
      if (!hit || !composedContains(el, hit)) return undefined;
      // Labels and icons belong to their button. A separate interactive
      // descendant at its centre has its own owner.
      for (let child = hit; child !== el; child = composedParent(child)) {
        if (child.matches('button,a[href],input,textarea,select,iframe,[role="button"]')) return undefined;
      }
      return state;
    } catch (_) {
      return undefined;
    }
  };
  const frameLimitationsOf = (rootList) => {
    const frames = [];
    let unavailableCount = 0;
    for (const root of rootList) {
      for (const frame of root.querySelectorAll?.('iframe') || []) {
        try { if (frame.contentDocument?.documentElement) continue; } catch (_) {}
        unavailableCount += 1;
        if (frames.length >= 32) continue;
        let url = null;
        try {
          const parsed = new URL(frame.getAttribute('src') || '', frame.ownerDocument.baseURI);
          if (['http:', 'https:'].includes(parsed.protocol)) url = `${parsed.origin}${parsed.pathname}`.slice(0, 2048);
        } catch (_) {}
        frames.push({ reason: 'cross_origin_or_sandboxed_frame', url, title: (frame.title || '').slice(0, 240), visible: isObservable(frame), bounds: viewportBoundsOf(frame) });
      }
    }
    return { unavailableCount, detailsOmitted: unavailableCount > frames.length, frames };
  };
  const describe = (el, ref, optionBudget = 0) => {
    const rect = viewportBoundsOf(el);
    const name = textOf(el);
    const navigationTarget = navigationTargetOf(el);
    const value = valueOf(el);
    const pressed = pressedOf(el, rect);
    return {
      ref,
      tag: String(el.tagName || '').toLowerCase(),
      role: roleOf(el),
      name,
      href: navigationTarget,
      inputType: el.type || null,
      enabled: enabledOf(el),
      value: value === null ? null : value.slice(0, 2000),
      valueTruncated: value === null ? null : value.length > 2000,
      checked: checkedOf(el),
      ...(pressed === undefined ? {} : { pressed }),
      options: el.tagName === 'SELECT' ? Array.prototype.slice.call(el.options, 0, Math.min(100, optionBudget)).map(option => ({ value: option.value.slice(0, 512), label: option.label.slice(0, 240), selected: option.selected, enabled: !option.matches(':disabled') })) : null,
      optionCount: el.tagName === 'SELECT' ? el.options.length : null,
      selectedValues: el.tagName === 'SELECT' ? Array.prototype.slice.call(el.selectedOptions, 0, 101).map(option => option.value.slice(0, 512)) : null,
      files: el.type === 'file' ? Array.from(el.files || []).slice(0, 20).map(file => ({ name: file.name, size: file.size })) : null,
      fileCount: el.type === 'file' ? el.files?.length || 0 : null,
      visible: rect.width > 0 && rect.height > 0 && getComputedStyle(el).visibility !== 'hidden',
      bounds: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
      locatorFingerprint: {
        tag: String(el.tagName || '').toLowerCase(),
        id: el.id || null,
        testId: el.getAttribute?.('data-testid') || null,
        name: el.getAttribute?.('name') || null,
        href: navigationTarget,
        cssPath: cssPath(el),
        textHash: name,
      },
    };
  };
  const hashText = (value) => {
    let hash = 2166136261;
    for (let index = 0; index < value.length; index += 1) {
      hash ^= value.charCodeAt(index);
      hash = Math.imul(hash, 16777619);
    }
    return (hash >>> 0).toString(16).padStart(8, '0');
  };
  const contextControlSelector = interactiveSelector;
  const contextDiscoveryControls = 'button,input,textarea,select,[contenteditable="true"],[role="button"],[role="textbox"],[role="combobox"],[role="checkbox"],[role="switch"]';
  const contextText = (container, cache) => {
    if (cache.has(container)) return cache.get(container);
    const parts = [];
    const walker = container.ownerDocument.createTreeWalker(container, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const parent = walker.currentNode.parentElement;
      const value = walker.currentNode.textContent.trim();
      if (!value || !parent || parent.closest(`${contextDiscoveryControls},script,style,noscript,template`)) continue;
      if (!isObservable(parent)) continue;
      parts.push(value);
    }
    const value = parts.join(' ').replace(/\s+/g, ' ');
    cache.set(container, value);
    return value;
  };
  const targetContextFingerprint = (element, cache = new Map()) => {
    if (!element) return '';
    const parts = [String(element.tagName), roleOf(element), element.id || '', element.getAttribute?.('name') || '', navigationTargetOf(element) || ''];
    if (!element.isContentEditable && !['INPUT','TEXTAREA','SELECT'].includes(element.tagName)) parts.push(textOf(element));
    let owner = null;
    for (let ancestor = element; ancestor; ancestor = composedParent(ancestor)) {
      if (ancestor.matches('tr,[role="row"],li,[role="listitem"],article,fieldset,[role="group"],[data-row-id],[data-item-id]')) { owner = ancestor; break; }
    }
    let branch = element;
    if (!owner) {
      for (let parent = composedParent(element); parent && !parent.matches('body,html,main,[role="main"]'); parent = composedParent(parent)) {
        // Do not promote an unrelated toolbar to the entire collection.
        if (parent.querySelector('tr,[role="row"],li,[role="listitem"],article,main')) break;
        if (contextText(parent, cache)) { owner = parent; break; }
        branch = parent;
      }
      if (!owner && branch !== element && branch.querySelectorAll(contextControlSelector).length > 1) owner = branch;
    }
    const appendContext = (context) => {
      parts.push(context.tagName, context.id || '', context.getAttribute('role') || '', contextText(context, cache));
      for (const attribute of ['aria-label','data-id','data-key','data-row-id','data-item-id']) parts.push(context.getAttribute(attribute) || '');
      // A row label is often itself a link, button or readonly input. Retain
      // those identities; only the action target's own editable value may
      // change as part of the approved input sequence.
      for (const control of [context, ...context.querySelectorAll(contextControlSelector)]) {
        if (control === element || !control.matches(contextControlSelector) || !isObservable(control)) continue;
        parts.push(control.tagName, control.id || '', roleOf(control), textOf(control), navigationTargetOf(control) || '', control.getAttribute('name') || '');
        if ('value' in control) parts.push(String(control.value));
        if ('checked' in control) parts.push(String(control.checked));
      }
    };
    if (owner) appendContext(owner);
    else {
      // Bare inline controls can be associated with a sibling label without
      // including a document-wide clock above or below their row.
      const bounds = element.getBoundingClientRect();
      for (const sibling of [branch.previousElementSibling, branch.nextElementSibling]) {
        if (!sibling || feedbackNodes.has(sibling)) continue;
        const rect = sibling.getBoundingClientRect();
        if (rect.bottom > bounds.top && rect.top < bounds.bottom && rect.height <= Math.max(80, bounds.height * 3)) appendContext(sibling);
      }
    }
    for (const attribute of ['aria-labelledby','aria-describedby']) {
      for (const id of (element.getAttribute(attribute) || '').split(/\s+/).filter(Boolean)) {
        const label = element.getRootNode().getElementById?.(id) || element.ownerDocument.getElementById(id);
        parts.push(id, label?.innerText || label?.textContent || '');
      }
    }
    return hashText(parts.join('\u001f'));
  };
  const interactionFingerprintOf = (elements = observableElements(), contextCache = new Map()) => {
    const interactiveState = elements.map((element) => {
      const rect = viewportBoundsOf(element);
      const style = getComputedStyle(element);
      return [
        String(element.tagName || '').toLowerCase(),
        element.id || '',
        element.getAttribute?.('name') || '',
        element.getAttribute?.('role') || '',
        element.getAttribute?.('aria-label') || '',
        navigationTargetOf(element) || '',
        element.type || '',
        element.disabled ? 'disabled' : 'enabled',
        String(checkedOf(element)),
        String(pressedAttribute(element)),
        element.type === 'file' ? `${element.files?.length || 0}:${Array.from(element.files || []).slice(0, 20).map(file => `${file.name}:${file.size}`).join('|')}` : '',
        enabledOf(element) ? 'enabled' : 'disabled',
        Number.isInteger(element.selectedIndex) ? String(element.selectedIndex) : '',
        element.tagName === 'SELECT' ? hashText([element.options.length, element.selectedOptions.length, ...Array.prototype.slice.call(element.options, 0, 100).map(option => [option.value, option.selected, option.matches(':disabled')].join(':')), ...Array.prototype.slice.call(element.selectedOptions, 0, 101).map(option => option.value)].join('|')) : '',
        style.display,
        style.visibility,
        style.opacity,
        Math.round(rect.x),
        Math.round(rect.y),
        Math.round(rect.width),
        Math.round(rect.height),
        textOf(element),
        hashText(valueOf(element) || ''),
        targetContextFingerprint(element, contextCache),
      ].join('\u001f');
    }).join('\u001e');
    return `v5|${navigationGeneration}|${location.href}|${scrollX}|${scrollY}|${innerWidth}|${innerHeight}|${hashText(interactiveState)}`;
  };
  const observedTextOf = (rootList = roots()) => {
    const rendered = (element) => {
      if (!element) return false;
      for (let ancestor = element; ancestor; ancestor = composedParent(ancestor)) {
        const style = getComputedStyle(ancestor);
        if (style.display === 'none') return false;
      }
      return true;
    };
    const text = [];
    for (const root of rootList) {
      const ownerDocument = root.nodeType === Node.DOCUMENT_NODE ? root : root.ownerDocument;
      let included = true;
      for (let ownerWindow = ownerDocument.defaultView; ownerWindow && ownerWindow !== window.top;) {
        const frame = ownerWindow.frameElement;
        if (!frame || !isObservable(frame)) { included = false; break; }
        ownerWindow = frame.ownerDocument.defaultView;
      }
      if (!included) continue;
      if (root.nodeType === Node.DOCUMENT_NODE) {
        if (rendered(root.body)) text.push(root.body.innerText || '');
      } else if (rendered(root.host)) {
        for (const child of root.childNodes) {
          // Visibility is inherited but descendants can override it. innerText
          // already follows those rendered descendant values; display:none
          // on any ancestor still suppresses the entire subtree.
          if (child.nodeType === Node.TEXT_NODE && getComputedStyle(root.host).visibility === 'visible') text.push(child.textContent || '');
          else if (child.nodeType === Node.ELEMENT_NODE && rendered(child)
            && !child.matches('script,style,noscript,template')) text.push(child.innerText || '');
        }
      }
    }
    return text.join('\n');
  };
  const domFingerprintOf = (interactionFingerprint = interactionFingerprintOf(), text = observedTextOf()) => {
    return `${interactionFingerprint}|${hashText(text)}`;
  };
  const actionVerificationBaseline = () => ({
    url: location.href,
    userEpoch: runtime.userEpoch,
    domFingerprint: domFingerprintOf(),
    observationOptions: { ...runtime.observationOptions },
  });
  // The host intersects cell hashes from before and after screen capture.
  // Retain only the latest index. Older receipts can use unchanged cells.
  let coordinateGrid = null;
  const coordinateHeader = () => hashText(JSON.stringify([
    performance.timeOrigin, navigationGeneration, location.href, scrollX, scrollY, viewportGeometry(),
  ]));
  const newCoordinateGrid = () => {
    const size = Math.max(96, Math.ceil(Math.max(innerWidth, innerHeight) / 32));
    const columns = Math.max(1, Math.ceil(innerWidth / size));
    const rows = Math.max(1, Math.ceil(innerHeight / size));
    const cells = Array.from({ length: columns * rows }, () => ({ hash: 2166136261, members: [] }));
    return { header: coordinateHeader(), size, columns, rows, cells, wide: [] };
  };
  const geometryId = (element) => {
    if (!element) return 0;
    if (!runtime.geometryIds.has(element)) runtime.geometryIds.set(element, ++runtime.nextGeometryId);
    return runtime.geometryIds.get(element);
  };
  const coordinateStamp = (element, rect, cache) => {
    if (cache.stamps.has(element)) return cache.stamps.get(element);
    const style = getComputedStyle(element);
    if (style.display === 'none') return null;
    let previous = element.previousElementSibling;
    while (previous && feedbackNodes.has(previous)) previous = previous.previousElementSibling;
    const contextual = element.matches(interactiveSelector) || element.matches('tr,[role="row"],li,[role="listitem"],article,fieldset,[data-row-id],[data-item-id]');
    const parent = composedParent(element);
    // Overflow can place a hit outside its parent's box. Carry its composed
    // ancestry so reparenting, clipping and stacking still invalidate the hit.
    const ancestor = parent && (cache.stamps.get(parent) ?? coordinateStamp(parent, parent.getBoundingClientRect(), cache));
    const stamp = hashText([geometryId(element), ancestor, geometryId(previous),
      rect.x, rect.y, rect.width, rect.height, style.display, style.visibility, style.pointerEvents,
      style.position, style.zIndex, style.order, style.opacity, style.transform, style.translate,
      style.rotate, style.scale, style.isolation, style.filter, style.perspective, style.contain,
      style.overlay, style.mixBlendMode, style.clipPath, style.borderRadius, style.overflowX,
      style.overflowY, element.scrollLeft, element.scrollTop,
      element.getAttribute('data-row-id'), element.getAttribute('data-item-id'),
      element.getAttribute('data-key'), element.getAttribute('aria-label'),
      contextual ? targetContextFingerprint(element, cache.context) : '', contextual ? enabledOf(element) : '',
      contextual ? checkedOf(element) : '', contextual ? pressedAttribute(element) : '',
      contextual ? hashText(valueOf(element) || '') : ''].join('|'));
    cache.stamps.set(element, stamp);
    return stamp;
  };
  const indexCoordinateElement = (grid, element, contextCache) => {
    // Frame contents require element references. Index the outer frame so an
    // iframe which moves over a top-level target still invalidates that point.
    if (element.ownerDocument !== document) return;
    if (feedbackNodes.size) {
      for (let node = element; node; node = composedParent(node)) if (feedbackNodes.has(node)) return;
    }
    const rect = element.getBoundingClientRect();
    if (!rect.width || !rect.height || rect.left >= innerWidth || rect.top >= innerHeight || rect.right <= 0 || rect.bottom <= 0) return;
    const stamp = coordinateStamp(element, rect, contextCache);
    if (stamp === null) return;
    const numericStamp = parseInt(stamp, 16);
    const left = Math.max(0, Math.floor(rect.left / grid.size));
    const top = Math.max(0, Math.floor(rect.top / grid.size));
    const right = Math.min(grid.columns, Math.ceil(rect.right / grid.size));
    const bottom = Math.min(grid.rows, Math.ceil(rect.bottom / grid.size));
    const record = { element, stamp, left, top, right, bottom };
    const wide = (right - left) * (bottom - top) > 9;
    // Store a large canvas or page shell once even when it spans every cell.
    if (wide) grid.wide.push(record);
    for (let y = top; y < bottom; y++) {
      for (let x = left; x < right; x++) {
        const cell = grid.cells[y * grid.columns + x];
        cell.hash = Math.imul(cell.hash ^ numericStamp, 16777619) >>> 0;
        if (!wide) cell.members.push(record);
      }
    }
  };
  const confirmCoordinate = (receipt, point, target) => {
    const grid = coordinateGrid;
    const [header, cells] = String(receipt || '').split(':');
    if (!grid) throw new Error('stale observation: screenshot coordinate evidence expired');
    const x = Math.floor(point.x / grid.size), y = Math.floor(point.y / grid.size);
    const index = y * grid.columns + x;
    const cell = grid?.cells[index];
    if (!cell || header !== grid.header || header !== coordinateHeader()
        || cells?.split(',')[index] !== cell.hash.toString(16)) {
      throw new Error('stale observation: screenshot coordinate target changed');
    }
    const members = cell.members.concat(grid.wide.filter(item => item.left <= x && x < item.right && item.top <= y && y < item.bottom));
    if (!members.some(record => record.element === target)) throw new Error('stale observation: new element covers screenshot point');
    const contextCache = { stamps: new Map(), context: new Map() };
    for (const { element, stamp } of members) {
      if (!element.isConnected || coordinateStamp(element, element.getBoundingClientRect(), contextCache) !== stamp) {
        throw new Error('stale observation: screenshot coordinate geometry changed');
      }
    }
  };
  const selectionOf = (options) => {
    const query = typeof options.query === 'string' ? options.query.trim() : '';
    const offset = options.offset ?? 0;
    if ([...query].length > 240 || !Number.isSafeInteger(offset) || offset < 0) throw new Error('Invalid browser observation query or offset');
    return { query, offset };
  };
  // A settle probe is a witness, never a new actionable observation. In
  // particular it must not clear refs or replace a concurrent capture's grid.
  const matchedFormControl = (id, selected) => {
    const form = id && presentation?.id === id && presentation.form;
    if (!form || document.readyState !== 'complete' || document.hidden
        || form.url !== location.href || form.epoch !== runtime.userEpoch
        || !form.el.isConnected || runtime.refs.get(form.ref) !== form.el
        || !selected.includes(form.el) || !enabledOf(form.el)) return false;
    if (!form.options) return checkedOf(form.el) === form.checked;
    return form.el.selectedOptions.length === form.options.length
      && form.options.every(({ option, value }) =>
        option.selected && option.value === value && option.closest('select') === form.el);
  };
  const probeAction = (options = {}, formId = null) => {
    const { query, offset } = selectionOf(options);
    const rootList = roots();
    const selected = matchingElements(rootList, query).slice(offset, offset + 300);
    const interaction = interactionFingerprintOf(selected);
    return {
      url: location.href, userEpoch: runtime.userEpoch,
      domFingerprint: domFingerprintOf(interaction, observedTextOf(rootList)),
      ...(formId ? { formMatched: matchedFormControl(formId, selected) } : {}),
    };
  };
  runtime.observe = (options = {}, captureCoordinates = true, witnessOnly = false) => {
    const { query, offset } = selectionOf(options);
    const textQuery = typeof options.textQuery === 'string' && options.textQuery.length ? options.textQuery : null;
    runtime.observationOptions = { query, offset, textQuery };
    const grid = captureCoordinates ? newCoordinateGrid() : null;
    const contextCache = { stamps: new Map(), context: new Map() };
    let privateInputVisible = false;
    const opaqueAreas = [];
    const rootList = roots(element => {
      if (grid) indexCoordinateElement(grid, element, contextCache);
      if (element.tagName === 'IFRAME' && isObservable(element)) {
        try {
          if (!element.contentDocument?.documentElement) {
            const rect = viewportBoundsOf(element, true);
            const v = window.visualViewport;
            const x = rect.x - (v?.offsetLeft || 0), y = rect.y - (v?.offsetTop || 0);
            // The WebView screenshot may include a classic scrollbar while
            // visualViewport excludes it. Cover both inverse projections.
            const w = innerWidth / (v?.scale || 1), h = innerHeight / (v?.scale || 1);
            const vw = v?.width || w, vh = v?.height || h;
            if (x < Math.max(w,vw) && y < Math.max(h,vh) && x + rect.width > 0 && y + rect.height > 0) {
              if (opaqueAreas.length >= 32) privateInputVisible = true;
              else opaqueAreas.push([Math.min(x/w, x/vw), Math.min(y/h, y/vh),
                Math.max((x+rect.width)/w, (x+rect.width)/vw),
                Math.max((y+rect.height)/h, (y+rect.height)/vh)]);
            }
          }
        } catch { privateInputVisible = true; }
      }
      if (!privateInputVisible && formField(element) && privateControl(element) && isObservable(element)) {
        const rect = viewportBoundsOf(element);
        privateInputVisible = rect.x < innerWidth && rect.y < innerHeight && rect.x + rect.width > 0 && rect.y + rect.height > 0;
      }
    });
    if (grid) coordinateGrid = grid;
    const coordinateFingerprint = grid ? grid.header + ':' + grid.cells.map(cell => cell.hash.toString(16)).join(',') : '';
    const matches = matchingElements(rootList);
    const selected = matches.slice(offset, offset + 300);
    // The before-capture witness requires only identity and geometry.
    // Do not build every locator or export the document body for it.
    // A text query still needs its regular completeness checks below.
    if (witnessOnly && !textQuery) {
      return {
        url: location.href, readyState: document.readyState,
        userEpoch: runtime.userEpoch, coordinateFingerprint, textMatch: null, privateInputVisible, opaqueAreas,
        interactionFingerprint: interactionFingerprintOf(selected, contextCache.context),
      };
    }
    runtime.refs = new Map();
    let optionBudget = 400;
    const elements = selected.map((el) => {
      // Screenshot confirmation and settling may take further snapshots. A
      // reference belongs to the actual element, not the snapshot counter.
      let ref = runtime.refIds.get(el);
      if (!ref) {
        ref = `e_${++runtime.nextRefId}`;
        runtime.refIds.set(el, ref);
      }
      runtime.refs.set(ref, el);
      const description = describe(el, ref, optionBudget);
      optionBudget -= description.options?.length || 0;
      return description;
    });
    // This synchronous capture has one selection and one interaction digest.
    // Native screenshot confirmation still performs a separate fresh capture.
    const interactionFingerprint = interactionFingerprintOf(selected, contextCache.context);
    const text = observedTextOf(rootList);
    const frameLimitations = frameLimitationsOf(rootList);
    // DOM cannot distinguish a light-DOM-only custom element from one with a
    // closed shadow root. Do not use that uncertainty as proof of absence.
    const opaqueCustomElement = textQuery !== null && rootList.some(root => Array.from(root.querySelectorAll('*'))
      .some(element => element.localName.includes('-') && !element.shadowRoot));
    const incompleteReason = frameLimitations.unavailableCount > 0 ? 'inaccessible_frame'
      : opaqueCustomElement ? 'custom_element_shadow_root_unavailable' : null;
    return {
      url: location.href,
      title: document.title,
      readyState: document.readyState,
      text: text.slice(0, 30000),
      textMatch: textQuery === null ? null : { query: textQuery, found: text.includes(textQuery), complete: incompleteReason === null,
        ...(incompleteReason ? { incompleteReason } : {}) },
      viewport: { ...viewportGeometry(), privateInputVisible, opaqueAreas },
      historyLength: history.length,
      userEpoch: runtime.userEpoch,
      domFingerprint: domFingerprintOf(interactionFingerprint, text),
      interactionFingerprint,
      coordinateFingerprint,
      elements,
      observationCoverage: { query, offset, returned: elements.length, totalMatches: matches.length, hasMore: offset + elements.length < matches.length, nextOffset: offset + elements.length < matches.length ? offset + elements.length : null },
      frameLimitations,
    };
  };
  const validateAction = (input) => {
    if (input.userEpoch !== runtime.userEpoch) throw new Error('stale observation: user interacted with the page');
    // Passive clocks and FPS counters do not revoke unchanged targets.
    // Actionable state, exact element identity and user takeover still do.
    if (input.observedPoint) {
      if (resolveObservedPointer(input) !== input.targetRef) throw new Error('stale observation: browser hit target changed');
    } else if (input.coordinateOnly) {
      if (coordinateTarget(input, input.point) !== runtime.refs.get(input.targetRef)
        || (input.endPoint && coordinateTarget(input, input.endPoint) !== runtime.refs.get(input.endRef))) {
        throw new Error('stale observation: screenshot coordinate target changed');
      }
    } else if (input.interactionFingerprint !== interactionFingerprintOf()) {
      throw new Error('stale observation: interactive page state changed');
    }
    const el = input.targetRef ? runtime.refs.get(input.targetRef) : null;
    const end = input.endRef ? runtime.refs.get(input.endRef) : null;
    if (input.targetRef && (!el || !el.isConnected)) throw new Error('stale observation: target disappeared');
    if (input.endRef && (!end || !end.isConnected)) throw new Error('stale observation: drag destination disappeared');
    const verify = (element, ref, expected, label) => {
      if (!element || !expected) return;
      const current = describe(element, ref);
      if (!current.enabled && input.action !== 'highlight') throw new Error('Browser target is disabled');
      if (!current.visible && input.action !== 'upload_files') throw new Error('Browser target is not visible');
      if (current.role !== expected.role || current.name !== expected.name) {
        throw new Error('stale observation: target identity changed');
      }
      const before = expected.bounds;
      const after = current.bounds;
      if (['x','y','width','height'].some((key) => Math.abs(Number(before[key]) - Number(after[key])) > 4)) {
        throw new Error(`stale observation: ${label} bounds changed`);
      }
    };
    verify(el, input.targetRef, input.expected, 'target');
    verify(end, input.endRef, input.expectedEnd, 'drag destination');
    if (input.action === 'select') requestedSelectOptions(el, input);
    if (input.action === 'set_checked') checkedStateMatches(el, input);
    if (input.action === 'upload_files') {
      if (!el || el.tagName !== 'INPUT' || el.type !== 'file' || !enabledOf(el)) throw new Error('upload_files requires an enabled file input');
      if (!Array.isArray(input.files) || input.files.length > 20 || (!el.multiple && input.files.length > 1)) throw new Error('The file input does not accept this file count');
    }
    return { el, end };
  };
  const centerOf = (el) => {
    const rect = el.getBoundingClientRect();
    return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
  };
  // Feedback is presentation-only. Its completion cannot authorize input.
  const feedbackNodes = new Set();
  const captureTokens = new Map();
  let presentation = null;
  let lastCursorPoint = null;
  const trackFeedback = (node) => {
    feedbackNodes.add(node);
    if (captureTokens.size) node.style.setProperty('visibility', 'hidden', 'important');
    return node;
  };
  // A WebView draws its own pointer. Suppress the page cursor only inside
  // this document while the marker is visible. Use a private stylesheet so
  // no element styles, hit testing, layout or observed DOM IDs are changed.
  const ownCursor = (current, element, point, dragging) => {
    const releases = [];
    const owner = new AbortController();
    let timer;
    const release = current.releaseCursor = () => {
      clearTimeout(timer);
      owner.abort();
      for (const restore of releases.splice(0)) {
        try { restore(); } catch { /* document already navigated */ }
      }
      current.releaseCursor = null;
    };
    const takeover = () => {
      release();
      if (presentation === current && current.finished) cancelPresentation(current.id);
    };
    const roots = new Set([document, element?.ownerDocument, element?.getRootNode()]);
    for (const root of roots) {
      const doc = root?.ownerDocument || root;
      const view = doc?.defaultView;
      if (!view || !root.adoptedStyleSheets || !view.CSSStyleSheet) continue;
      try {
        const sheet = new view.CSSStyleSheet();
        sheet.replaceSync(':root, :root *, *:hover { cursor: none !important }');
        root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
        releases.push(() => { root.adoptedStyleSheets = root.adoptedStyleSheets.filter(item => item !== sheet); });
        const listen = {capture:true,passive:true,signal:owner.signal};
        view.addEventListener('pointermove', event => {
          if (!event.isTrusted || runtime.synthetic || (dragging && event.buttons)) return;
          if (current.finished || Math.abs(event.clientX - point.x) > 2 || Math.abs(event.clientY - point.y) > 2) takeover();
        },listen);
        view.addEventListener('blur', takeover, listen);
        doc.addEventListener('visibilitychange', takeover, listen);
        view.addEventListener('pagehide', takeover, listen);
      } catch { /* a restricted frame can continue with its own cursor */ }
    }
    // Independently bound a lost IPC acknowledgement.
    timer = setTimeout(() => {
      if (presentation === current) cancelPresentation(current.id);
      else release();
    }, 2000);
  };
  const cancelPresentation = (id) => {
    if (!presentation || presentation.id !== id) return false;
    presentation.form = null;
    presentation.releaseCursor?.();
    presentation.status = 'cancelled';
    presentation.finished = false;
    clearTimeout(presentation.idleTimer);
    clearInterval(presentation.guideCheck);
    presentation.guideEvents?.abort();
    presentation.guideEvents = null;
    presentation.animation?.cancel();
    presentation.animation = null;
    presentation.dragEvents?.abort();
    presentation.dragEvents = null;
    if (presentation.note) {
      presentation.note.canvas.width = 0;
      presentation.note.host.remove();
      presentation.note = null;
    }
    if (presentation.cursor) {
      presentation.cursor.remove();
      feedbackNodes.delete(presentation.cursor);
      presentation.cursor = null;
    }
    return true;
  };
  // A completed gesture releases all listeners and animation state. The last
  // hotspot stays visible between calls, including while the agent thinks.
  const finishPresentation = (id) => {
    const current = presentation;
    if (current?.id !== id || current.status !== 'arrived') return false;
    current.finished = true;
    current.form = null;
    current.animation = null;
    current.dragEvents?.abort();
    current.dragEvents = null;
    const cursor = current.cursor;
    if (!cursor) return true;
    // Unlike a pointer, a guide identifies one live control. Never re-parent
    // it onto a different route or the page behind a dismissed dialog.
    if (current.guide) {
      if (!cursor.isConnected || !cursor.getClientRects().length) return cancelPresentation(id);
      clearTimeout(current.idleTimer);
      current.idleTimer = setTimeout(() => cancelPresentation(id), current.note ? 4000 : 2200);
      return true;
    }
    // Clicking a modal can close or unmount the cursor's containing block.
    if (!cursor.isConnected || !cursor.getClientRects().length) {
      (document.fullscreenElement || document.documentElement).appendChild(trackFeedback(cursor));
      positionFeedback(cursor, cursor.firstElementChild, lastCursorPoint, cursorHotspot.x, cursorHotspot.y);
    }
    clearTimeout(current.idleTimer);
    current.idleTimer = setTimeout(() => {
      if (presentation !== current || current.status !== 'arrived') return;
      // End Fast feedback with the action. Never park the duplicate
      // arrow on top of a restored system cursor between model requests.
      if (current.fast) { cancelPresentation(current.id); return; }
      current.releaseCursor?.();
      cursor.dataset.nexaAction = 'idle';
      delete cursor.dataset.nexaDirection;
      cursor.querySelector('[data-nexa-action-badge]')?.remove();
    }, 650);
    return true;
  };
  runtime.presentationStatus = (id) => {
    if (presentation?.id !== id) return { id, status: 'unavailable' };
    // The WebView may deliver onfinish a frame after the animation ends.
    if (presentation.status === 'pending' && presentation.animation?.playState === 'finished') {
      presentation.status = 'arrived';
    }
    return { id, status: presentation.status };
  };
  runtime.cancelPresentation = cancelPresentation;
  runtime.beginCapture = (id) => {
    presentation?.releaseCursor?.();
    captureTokens.set(id, false);
    for (const node of feedbackNodes) {
      if (!node.isConnected) feedbackNodes.delete(node);
      else node.style.setProperty('visibility', 'hidden', 'important');
    }
    if (!feedbackNodes.size) { captureTokens.set(id, true); return { id }; }
    // Wait for the hidden state to reach a rendered frame before native capture.
    requestAnimationFrame(() => requestAnimationFrame(() => { if (captureTokens.has(id)) captureTokens.set(id, true); }));
    return { id };
  };
  runtime.captureStatus = (id) => ({ id, status: captureTokens.get(id) ? 'ready' : 'pending' });
  runtime.endCapture = (id) => {
    captureTokens.delete(id);
    if (!captureTokens.size) for (const node of feedbackNodes) {
      if (!node.isConnected) feedbackNodes.delete(node);
      else node.style.removeProperty('visibility');
    }
    return true;
  };
  runtime.setPointerAppearance = (appearance) => {
    pointerAppearance = appearance;
    presentation?.cursor?.querySelector('[data-nexa-accent]')?.setAttribute('stroke', appearance.accent);
  };
  const mouseButtonOf = (input) => ({ left: 0, middle: 1, right: 2 })[input.button] ?? 0;
  const pressedButtonsOf = (input) => ({ left: 1, middle: 4, right: 2 })[input.button] ?? 1;
  const pointerOptions = (input, point, detail = 1, pressed = false) => ({
    bubbles: true,
    cancelable: true,
    composed: true,
    clientX: point.x,
    clientY: point.y,
    button: mouseButtonOf(input),
    buttons: pressed ? pressedButtonsOf(input) : 0,
    pointerId: 1,
    pointerType: 'mouse',
    isPrimary: true,
    detail,
    altKey: input.modifiers?.includes('Alt') || false,
    ctrlKey: input.modifiers?.includes('Control') || false,
    metaKey: input.modifiers?.includes('Meta') || false,
    shiftKey: input.modifiers?.includes('Shift') || false,
  });
  const dispatchPointer = (el, type, input, point, detail = 1, pressed = false) => {
    const realm = el.ownerDocument?.defaultView || window;
    const EventType = type.startsWith('pointer') && realm.PointerEvent ? realm.PointerEvent : realm.MouseEvent;
    return el.dispatchEvent(new EventType(type, pointerOptions(input, point, detail, pressed)));
  };
  // The fixed containing block can be a transformed dialog or a zoomed root.
  // Map the glyph's own hotspot into viewport CSS pixels, just like input.
  const positionFeedback = (node, svg, point, hotspotX, hotspotY) => {
    node.style.transform = 'none';
    const matrix = svg.getScreenCTM();
    const determinant = matrix && matrix.a * matrix.d - matrix.b * matrix.c;
    if (!determinant || !Number.isFinite(determinant)) {
      node.remove();
      feedbackNodes.delete(node);
      return null;
    }
    const inverse = matrix.inverse();
    const at = ({x, y}) => {
      const { a, b, c, d, e, f } = inverse.translate(x - hotspotX, y - hotspotY);
      return `matrix(${a},${b},${c},${d},${e},${f})`;
    };
    node.style.transform = at(point);
    return at;
  };
  // The painted arrow tip and every native dispatch share this CSS-pixel hotspot.
  const cursorHotspot = { x: 3, y: 2 };
  // Each sample is a viewport hotspot. Run it through the same inverse
  // transform as the final hit, including in a scaled dialog or frame.
  const fastPointerFrames = (from, to, at, distance) => {
    const nx = (from.y - to.y) / distance, ny = (to.x - from.x) / distance;
    const towardCenter = nx * (innerWidth - from.x - to.x) + ny * (innerHeight - from.y - to.y);
    const bend = Math.min(18, distance * .06) * (towardCenter < 0 ? -1 : 1);
    return Array.from({ length: 9 }, (_, i) => {
      if (!i || i === 8) return { transform: at(i ? to : from) };
      const t = i / 8, offset = 4 * t * (1 - t) * bend;
      return { transform: at({
        x: Math.max(0, Math.min(innerWidth - 1, from.x + t * (to.x - from.x) + nx * offset)),
        y: Math.max(0, Math.min(innerHeight - 1, from.y + t * (to.y - from.y) + ny * offset)),
      }) };
    });
  };
  // Keep the artwork in CSS pixels. The viewport transform below already
  // accounts for zoom, so a desktop cursor scale would move the hotspot.
  const paintCursorArrow = svg => {
    const make = tag => document.createElementNS(svg.namespaceURI, tag);
    const defs = make('defs');
    const gloss = make('linearGradient');
    gloss.id = 'nexa-pointer-' + crypto.getRandomValues(new Uint32Array(2)).join('-');
    gloss.setAttribute('x2', '0');
    gloss.setAttribute('y2', '1');
    for (const [offset, color] of [['0%', '#fff'], ['45%', '#fff'], ['58%', '#eef4f9'], ['100%', '#c5d4e3']]) {
      const stop = make('stop');
      stop.setAttribute('offset', offset);
      stop.setAttribute('stop-color', color);
      gloss.appendChild(stop);
    }
    defs.appendChild(gloss);
    const tip = make('path');
    tip.setAttribute('d', 'M3 2 Q4 1.65 5.2 2.8 L18.5 14.5 Q20.5 16.4 17.7 16.8 L11.1 17.55 Q10.3 17.65 9.7 18.25 L5.9 22 Q4.0 23.7 3.9 20.9 L2.2 4 Q2.1 2.5 3 2 Z');
    tip.style.cssText = 'fill:url(#' + gloss.id + ') #fff;stroke:#263544;stroke-linejoin:round;stroke-width:1.4;pointer-events:none!important';
    const bevel = make('path');
    bevel.setAttribute('d', 'M3.75 4.2 L5.25 20.4 L9 16.95 Q9.7 16.3 11 16.15 L17.25 15.55');
    bevel.style.cssText = 'fill:none;stroke:#fffe;stroke-width:.85;stroke-linecap:round;stroke-linejoin:round;pointer-events:none!important';
    const accent = make('path');
    accent.setAttribute('data-nexa-accent', '');
    accent.setAttribute('d', 'M6.2 8 L6.8 13');
    accent.setAttribute('stroke', pointerAppearance.accent);
    accent.style.cssText = 'fill:none;stroke-width:1.6;stroke-linecap:round;pointer-events:none!important';
    svg.append(defs, tip, bevel, accent);
  };
  // No labels, field values, URLs or key names enter the document. The badge
  // is offset from the arrow, so every action uses the same exact hotspot.
  const cursorIcons = {
    click: 'M0 -6V-3 M-6 0H-3 M-4.3 -4.3L-2.3 -2.3 M0 0L5 2L3 3L2 5Z',
    double_click: 'M-5 -2Q-4 -5 -1 -4T-2 0L-5 4H0 M2 -1L6 3M6 -1L2 3',
    right_click: 'M-4 -1V-2A4 4 0 0 1 4 -2V2A4 4 0 0 1 -4 2Z M0 -6V-1H4 M2 -4V-2',
    drag: 'M-6 0H6M0 -6V6M-4 -2L-6 0L-4 2M4 -2L6 0L4 2M-2 -4L0 -6L2 -4M-2 4L0 6L2 4',
    type: 'M-3 -5H3 M0 -5V5 M-3 5H3',
    press: 'M-6 -4H6V4H-6Z M-3 -1H-2 M0 -1H.1 M2 -1H3 M-3 1.5H3',
    set_checked: 'M-5 0L-1 4L5 -4',
    select: 'M-4 -4H4M-4 0H1M-4 4H-1M2 3L4 5L7 1',
    hover: 'M-7 0Q0 -9 7 0Q0 9 -7 0ZM0 -1.5A1.5 1.5 0 1 0 .1 -1.5',
    upload_files: 'M0 2V-6M-4 -2L0 -6L4 -2M-5 2V5H5V2',
  };
  const addActionBadge = (cursor, svg, input, point) => {
    const action = input.action === 'click' && input.button === 'right' ? 'right_click' : input.action;
    cursor.dataset.nexaAction = action;
    if (action !== 'scroll' && !Object.hasOwn(cursorIcons, action)) return;
    const badge = document.createElementNS(svg.namespaceURI, 'g');
    badge.setAttribute('data-nexa-action-badge', '');
    badge.style.cssText = 'pointer-events:none!important;stroke:#fff;stroke-width:1.65;stroke-linecap:round;stroke-linejoin:round;fill:none';
    const x = point.x + 36 > innerWidth ? -10 : 26;
    const y = point.y + 35 > innerHeight ? -10 : 24;
    badge.setAttribute('transform', 'translate(' + x + ' ' + y + ')');
    const disk = document.createElementNS(svg.namespaceURI, 'circle');
    disk.setAttribute('r', '10');
    disk.style.cssText = 'fill:#25272b;stroke:#fff;stroke-width:1.25;pointer-events:none!important';
    badge.appendChild(disk);
    const stroke = (d, opacity = 1) => {
      const path = document.createElementNS(svg.namespaceURI, 'path');
      path.setAttribute('d', d);
      path.style.cssText = 'fill:none;stroke:#fff;pointer-events:none!important;opacity:' + opacity;
      badge.appendChild(path);
    };
    if (action === 'scroll') {
      const horizontal = Math.abs(input.scrollX || 0) > Math.abs(input.scrollY || 0);
      const forward = (horizontal ? input.scrollX : input.scrollY) > 0;
      cursor.dataset.nexaDirection = horizontal ? (forward ? 'right' : 'left') : (forward ? 'down' : 'up');
      // A wheel hub and two chevrons. Emphasize the requested direction.
      const angle = (horizontal ? -90 : 0) + (forward ? 0 : 180);
      badge.setAttribute('transform', badge.getAttribute('transform') + ' rotate(' + angle + ')');
      stroke('M-3 -3L0 -6L3 -3', .48);
      stroke('M0 -.4V.4M-3 3L0 6L3 3');
    } else stroke(cursorIcons[action]);
    svg.appendChild(badge);
  };
  // CSS z-index cannot lift a cursor over a modal top layer. Resolve the
  // containing iframe in the rendering document, then cross shadow hosts
  // and slots to find the actual layer containing the observed control.
  const feedbackParent = (el, doc) => {
    while (el && el.ownerDocument !== doc) el = el.ownerDocument.defaultView?.frameElement;
    for (let parent = el; parent; parent = composedParent(parent)) {
      if (parent === doc.fullscreenElement || parent.matches('dialog[open], [popover]')) return parent;
    }
    return doc.fullscreenElement || doc.documentElement;
  };
  const visibleFeedback = node => {
    if (!node?.isConnected || !node.getClientRects().length) return false;
    const style = getComputedStyle(node);
    return style.visibility === 'visible' && style.opacity !== '0'
      && node.checkVisibility?.({ checkOpacity: true, checkVisibilityCSS: true }) !== false;
  };
  // A label is public, user-approved text. Paint it as pixels, with a
  // separate Nexa signature. It must not join the DOM text, the next model
  // observation, accessibility controls or the page's input hit targets.
  const paintGuideLabel = (cursor, label, bounds) => {
    const host = document.createElement('span');
    host.dataset.nexaGuideLabel = '';
    host.setAttribute('aria-hidden', 'true');
    host.inert = true;
    host.style.cssText = 'all:initial;position:absolute!important;display:block!important;visibility:inherit!important;pointer-events:none!important;overflow:hidden;border-radius:12px;background:#1c1e24;box-shadow:0 0 0 1px #ffffffb8,0 3px 10px #0003;';
    const canvas = document.createElement('canvas');
    const ctx = canvas.getContext('2d');
    if (!ctx) return null;
    const font = '500 13px system-ui, sans-serif';
    ctx.font = font;
    const inset = 8, padding = 11;
    // A transformed modal or popover becomes its own clipping boundary.
    // A tooltip can have "visible" CSS while part of its bitmap is cut off.
    const parent = cursor.parentElement;
    const clip = parent && parent !== document.documentElement ? parent.getBoundingClientRect() : null;
    const left = Math.max(0, clip?.left || 0) + inset;
    const top = Math.max(0, clip?.top || 0) + inset;
    const right = Math.min(innerWidth, document.documentElement.clientWidth || innerWidth, clip?.right ?? innerWidth) - inset;
    const bottom = Math.min(innerHeight, document.documentElement.clientHeight || innerHeight, clip?.bottom ?? innerHeight) - inset;
    const body = Math.ceil(ctx.measureText('Nexa').width) + 2 * padding + 3;
    const available = Math.min(270, right - left - body - padding);
    if (available < 40) return null;
    const lines = [];
    let line = '';
    const parts = typeof Intl.Segmenter === 'function'
      ? Array.from(new Intl.Segmenter(undefined, {granularity:'word'}).segment(label), part => part.segment)
      : Array.from(label);
    for (const part of parts) {
      if (ctx.measureText(line + part).width > available) {
        if (line.trim()) lines.push(line.trim());
        line = '';
        if (ctx.measureText(part).width > available) return null;
      }
      line += part;
    }
    if (line.trim()) lines.push(line.trim());
    if (!lines.length) return null;
    const width = body + Math.ceil(Math.max(...lines.map(l => ctx.measureText(l).width))) + padding;
    const height = 14 + 19 * lines.length;
    const shape = cursor.querySelector('[data-nexa-guide]').getBoundingClientRect();
    const target = bounds.width <= 480 && bounds.height <= 160 ? bounds : shape;
    const minX = Math.min(shape.left, target.x), maxX = Math.max(shape.right, target.x + target.width);
    const minY = Math.min(shape.top, target.y), maxY = Math.max(shape.bottom, target.y + target.height);
    const cx = Math.max(left, Math.min((minX + maxX - width) / 2, right - width));
    const cy = Math.max(top, Math.min((minY + maxY - height) / 2, bottom - height));
    const position = [[cx, maxY + inset], [cx, minY - height - inset], [maxX + inset, cy], [minX - inset - width, cy]]
      .find(([x,y]) => x >= left && y >= top && x + width <= right && y + height <= bottom);
    if (!position) return null;
    // Oversample text in transformed WebViews and align the composited
    // origin to the display pixel grid to avoid blurry fractional edges.
    const dpr = devicePixelRatio || 1;
    const dpi = Math.max(2, Math.min(4, Math.ceil(dpr * 2)));
    canvas.width = Math.ceil(width * dpi);
    canvas.height = Math.ceil(height * dpi);
    ctx.scale(dpi, dpi);
    ctx.font = '600 13px system-ui, sans-serif';
    ctx.textBaseline = 'middle';
    ctx.fillStyle = '#88eed4';
    ctx.fillText('Nexa', padding, height / 2);
    ctx.font = font;
    ctx.fillStyle = '#fafbfd';
    lines.forEach((text,i) => ctx.fillText(text, body, 16.5 + i * 19));
    const origin = cursor.getBoundingClientRect();
    host.style.left = (Math.round(position[0] * dpr) / dpr - origin.left) + 'px';
    host.style.top = (Math.round(position[1] * dpr) / dpr - origin.top) + 'px';
    host.style.width = width + 'px';
    host.style.height = height + 'px';
    canvas.style.cssText = 'display:block;width:100%;height:100%;pointer-events:none!important';
    host.attachShadow({mode:'closed'}).appendChild(canvas);
    cursor.appendChild(host);
    const rect = host.getBoundingClientRect();
    if (Math.abs(rect.x-position[0]) > 1 || Math.abs(rect.y-position[1]) > 1 ||
        Math.abs(rect.width-width) > 1 || Math.abs(rect.height-height) > 1) return null;
    return { host, canvas };
  };
  const pulseAt = (el, point) => {
    const ownerDocument = el.ownerDocument || document;
    const pulse = ownerDocument.createElementNS('http://www.w3.org/2000/svg', 'svg');
    pulse.setAttribute('data-nexa-agent-click', 'true');
    pulse.setAttribute('aria-hidden', 'true');
    pulse.setAttribute('viewBox', '0 0 52 52');
    pulse.style.cssText = 'all:initial;position:fixed;z-index:2147483646;pointer-events:none!important;left:0;top:0;width:52px;height:52px;transform-origin:0 0';
    const ring = ownerDocument.createElementNS(pulse.namespaceURI, 'circle');
    ring.setAttribute('cx', '26'); ring.setAttribute('cy', '26'); ring.setAttribute('r', '24.75');
    ring.setAttribute('fill', 'none'); ring.setAttribute('stroke', pointerAppearance.accent); ring.setAttribute('stroke-width', '2.5');
    ring.style.cssText = 'transform-origin:center;pointer-events:none';
    pulse.appendChild(ring);
    feedbackParent(el, ownerDocument).appendChild(pulse);
    trackFeedback(pulse);
    if (!positionFeedback(pulse, pulse, point, 26, 26)) return;
    const reduced = pointerAppearance.reducedMotion || (ownerDocument.defaultView || window).matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    const animation = !reduced && ring.animate?.([
      { opacity: .88, transform: 'scale(.1538)' },
      { opacity: 0, transform: 'scale(1)' },
    ], { duration: 260, easing: 'ease-out' });
    const remove = () => { pulse.remove(); feedbackNodes.delete(pulse); };
    if (animation) {
      animation.onfinish = remove;
      animation.oncancel = remove;
    } else setTimeout(remove, 260);
  };
  const hoverAt = (el, input, point) => {
    for (const type of ['pointerover', 'mouseover', 'pointermove', 'mousemove']) dispatchPointer(el, type, input, point);
  };
  const clickAt = (el, input, detail = 1) => {
    const { bounds } = pointerTargetGeometry(el, input);
    const point = pointInOwnerDocument(el, { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 });
    hoverAt(el, input, point);
    if (input.observedPoint) validateAction(input);
    const beforeFocus = deepActiveElement(el.ownerDocument);
    const pointerDown = dispatchPointer(el, 'pointerdown', input, point, detail, true);
    const mouseDown = dispatchPointer(el, 'mousedown', input, point, detail, true);
    // Portable WebViews do not perform the default focus step for a
    // synthetic mousedown. Respect cancellation, never refocus another
    // element, and keep the verified viewport point stationary.
    try {
      if (pointerDown && mouseDown && mouseButtonOf(input) === 0 && el.isConnected && enabledOf(el)
        && (el.matches('input,textarea,select') || el.isContentEditable)
        && !privateControl(el) && beforeFocus !== el && deepActiveElement(el.ownerDocument) === beforeFocus) {
        if (input.observedPoint) validateAction(input);
        el.focus({ preventScroll: true });
      }
    } finally {
      dispatchPointer(el, 'pointerup', input, point, detail);
      dispatchPointer(el, 'mouseup', input, point, detail);
    }
    const button = mouseButtonOf(input);
    if (el.isConnected && enabledOf(el)) dispatchPointer(el, button === 1 ? 'auxclick' : button === 2 ? 'contextmenu' : 'click', input, point, detail);
    pulseAt(el, point);
    return point;
  };
  const dragBetween = (source, destination, input) => {
    const realm = source.ownerDocument?.defaultView || window;
    const prepared = dragGeometry(source, destination, input);
    const from = pointInOwnerDocument(source, { x: prepared.bounds.x, y: prepared.bounds.y });
    const to = pointInOwnerDocument(destination, { x: prepared.endBounds.x, y: prepared.endBounds.y });
    let transfer = null;
    try { transfer = realm.DataTransfer ? new realm.DataTransfer() : null; } catch (_) {}
    const dragEvent = (target, type, point) => {
      if (realm.DragEvent) target.dispatchEvent(new realm.DragEvent(type, { ...pointerOptions(input, point, 1, true), dataTransfer: transfer }));
      else dispatchPointer(target, type, input, point, 1, true);
    };
    hoverAt(source, input, from);
    dispatchPointer(source, 'pointerdown', input, from, 1, true);
    dispatchPointer(source, 'mousedown', input, from, 1, true);
    dragEvent(source, 'dragstart', from);
    const ownerDocument = source.ownerDocument || document;
    for (let step = 1; step <= 8; step += 1) {
      const progress = step / 8;
      const point = { x: from.x + (to.x - from.x) * progress, y: from.y + (to.y - from.y) * progress };
      const target = ownerDocument === destination.ownerDocument
        ? deepElementFromPoint(ownerDocument, point.x, point.y) || destination
        : destination;
      dispatchPointer(target, 'pointermove', input, point, 1, true);
      dispatchPointer(target, 'mousemove', input, point, 1, true);
    }
    dragEvent(destination, 'dragenter', to);
    dragEvent(destination, 'dragover', to);
    dragEvent(destination, 'drop', to);
    dragEvent(source, 'dragend', to);
    dispatchPointer(destination, 'pointerup', input, to);
    dispatchPointer(destination, 'mouseup', input, to);
    pulseAt(destination, to);
  };
  runtime.invalidateForUserTakeover = () => {
    coordinateGrid = null;
    if (presentation) cancelPresentation(presentation.id);
    lastCursorPoint = null;
    runtime.userEpoch += 1;
    runtime.refs = new Map();
  };
  runtime.previewAction = (input) => {
    const { el } = validateAction(input);
    const guide = input.action === 'highlight';
    if (guide && (!el || !input.showCursor || input.systemPointer || document.hidden)) {
      throw new Error('Highlight requires an observed target in the visible tab');
    }
    if (input.guideLabel != null && (!guide || typeof input.guideLabel !== 'string'
      || !input.guideLabel.trim() || Array.from(input.guideLabel).length > 40
      || /[\p{C}\p{Zl}\p{Zp}<>]/u.test(input.guideLabel)
      || privateControl(el))) {
      throw new Error('A guide label requires a non-sensitive highlight target and short plain text');
    }
    if (input.pointerAppearance) runtime.setPointerAppearance(input.pointerAppearance);
    if (presentation) cancelPresentation(presentation.id);
    const current = presentation = { id: String(input.presentationId || ''), status: 'arrived', guide, fast: !!input.fastFeedback };
    // Keep the form witness in this document only. A settle probe receives
    // just the operation ID and cannot send selected values to another page.
    if (input.shortGlide && (input.action === 'set_checked' || input.action === 'select')) {
      current.form = {
        el, ref: input.targetRef, url: location.href, epoch: runtime.userEpoch, checked: input.checked,
        options: input.action === 'select'
          ? requestedSelectOptions(el, input).map(option => ({ option, value: option.value })) : null,
      };
    }
    let durationMs = 0;
    if ((input.showCursor || input.systemPointer) && ['move','hover','highlight','click','double_click','drag','scroll','set_checked','select','type','press','upload_files'].includes(input.action)) {
      const element = el;
      const bounds = element && viewportBoundsOf(element);
      const point = input.point || (bounds?.width && bounds.height && {
        x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2,
      }) || lastCursorPoint || { x: innerWidth / 2, y: innerHeight / 2 };
      if (point && Number.isFinite(point.x) && Number.isFinite(point.y)) {
        // Always pass an explicit point. A guide must not scroll a control
        // into view, focus it, move the user's pointer or synthesize input.
        if (guide) pointerTargetGeometry(el, { ...input, point }, null, false);
        const cursor = document.createElement('div');
        if (input.systemPointer) cursor.dataset.nexaSystemFeedback = '';
        else cursor.dataset.nexaAgentCursor = '';
        cursor.setAttribute('aria-hidden', 'true');
        cursor.inert = true;
        const [width, height] = guide || input.systemPointer ? [24, 28] : [21, 24];
        cursor.style.cssText = `all:initial;position:fixed;pointer-events:none;z-index:2147483647;left:0;top:0;width:${width}px;height:${height}px;transform-origin:0 0;filter:drop-shadow(0 1px 1px #0006);`;
        if (guide) cursor.style.filter = 'none';
        cursor.style.setProperty('pointer-events', 'none', 'important');
        const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
        svg.setAttribute('focusable', 'false');
        svg.style.cssText = 'display:block;width:100%;height:100%;overflow:visible;pointer-events:none!important';
        if (input.systemPointer || guide) {
          // Outline the whole control when possible, keeping the label legible.
          // An explicit point or a large canvas needs a precise local marker.
          const arrow = guide && input.highlightStyle === 'arrow';
          const outline = guide && !arrow && input.highlightStyle !== 'ring' && !input.point && bounds.width > 32 && bounds.width <= 480
            && bounds.height <= 160 && bounds.x >= 4 && bounds.y >= 4
            && bounds.x + bounds.width <= innerWidth - 4 && bounds.y + bounds.height <= innerHeight - 4;
          const box = outline || (guide && input.highlightStyle === 'box');
          const ring = document.createElementNS(svg.namespaceURI, arrow ? 'path' : box ? 'rect' : 'circle');
          if (arrow) {
            // A named control can be indicated at its inner edge so its
            // text stays readable. An explicit point keeps its exact tip.
            // Hit testing continues to use the original verified hotspot.
            const parent = feedbackParent(element, document);
            const clip = parent !== document.documentElement ? parent.getBoundingClientRect() : null;
            const insetX = input.point ? 0 : Math.max(0, Math.min(36, bounds.width/2 - 8));
            const insetY = input.point ? 0 : Math.max(0, Math.min(24, bounds.height/2 - 4));
            const dx = point.x - (clip?.left || 0) > 76 + insetX ? -1 : 1;
            const dy = point.y - (clip?.top || 0) > 54 + insetY ? -1 : 1;
            const x = cursorHotspot.x + dx * insetX, y = cursorHotspot.y + dy * insetY;
            ring.setAttribute('d', 'M ' + [x + dx*66, y + dy*44] + ' Q ' + [x + dx*25, y + dy*46, x, y]
              + ' M ' + [x + dx*18, y + dy*8] + ' L ' + [x, y, x + dx*2, y + dy*19]);
          } else if (box) {
            const width = outline ? bounds.width + 6 : 38;
            const height = outline ? bounds.height + 6 : 32;
            ring.setAttribute('x', String(cursorHotspot.x - width / 2));
            ring.setAttribute('y', String(cursorHotspot.y - height / 2));
            ring.setAttribute('width', String(width));
            ring.setAttribute('height', String(height));
            ring.setAttribute('rx', '8');
          } else {
            ring.setAttribute('cx', String(cursorHotspot.x));
            ring.setAttribute('cy', String(cursorHotspot.y));
            ring.setAttribute('r', guide ? '18' : '14');
          }
          ring.setAttribute('data-nexa-accent', '');
          ring.setAttribute('stroke', pointerAppearance.accent);
          ring.style.cssText = 'fill:none;stroke-width:2;stroke-linecap:round;stroke-linejoin:round;pointer-events:none!important';
          if (guide) {
            ring.setAttribute('data-nexa-guide', '');
            ring.style.strokeWidth = outline ? '2.5' : '3';
            // Crisp keylines keep the marker discernible against both
            // light and dark content at fractional zoom.
            for (const [ink, stroke] of [['#172126bf', 6], ['#fffffff5', 4.5]]) {
              const keyline = ring.cloneNode(false);
              keyline.removeAttribute('data-nexa-accent');
              keyline.removeAttribute('data-nexa-guide');
              keyline.style.stroke = ink;
              keyline.style.strokeWidth = String(stroke);
              svg.appendChild(keyline);
            }
          }
          svg.appendChild(ring);
        } else paintCursorArrow(svg);
        if (!guide) addActionBadge(cursor, svg, input, point);
        cursor.appendChild(svg);
        current.cursor = trackFeedback(cursor);
        feedbackParent(element, document).appendChild(cursor);
        const at = positionFeedback(cursor, svg, point, cursorHotspot.x, cursorHotspot.y);
        if (at && !guide && !input.systemPointer && !document.hidden && !captureTokens.size) {
          ownCursor(current, element, point, input.action === 'drag');
        }
        if (guide) {
          if (input.guideLabel) {
            try {
              current.note = at && paintGuideLabel(cursor, input.guideLabel, bounds);
              if (!current.note) throw new Error();
            } catch {
              cancelPresentation(current.id);
              throw new Error('Could not fit the guide label beside the verified control. No input was sent.');
            }
          }
          const events = current.guideEvents = new AbortController();
          const initialViewport = coordinateHeader();
          const controlName = element.matches(interactiveSelector) ? textOf(element) : null;
          const controlRole = roleOf(element);
          const initialType = element.type;
          const retire = () => { if (presentation === current) cancelPresentation(current.id); };
          const check = () => {
            if (!element.isConnected || !cursor.isConnected || document.hidden || initialViewport !== coordinateHeader()
              || (current.note && !cursor.contains(current.note.host))) return retire();
            try {
              if (element.type !== initialType || roleOf(element) !== controlRole ||
                  (controlName !== null && textOf(element) !== controlName)) return retire();
              const next = viewportBoundsOf(element);
              if (['x','y','width','height'].some(key => Math.abs(next[key] - bounds[key]) > 1)) return retire();
              const local = pointInOwnerDocument(element, point);
              const hit = deepElementFromPoint(element.ownerDocument, local.x, local.y);
              if (!hit || !composedContains(element, hit)) retire();
            } catch { retire(); }
          };
          for (const view of new Set([window, element.ownerDocument.defaultView])) {
            for (const type of ['scroll', 'resize', 'pagehide', 'pointerdown', 'keydown', 'visibilitychange']) {
              // A WebView can deliver the initial resize after the first
              // layout, with no change to either viewport or target geometry.
              view?.addEventListener(type, type === 'resize' || type === 'scroll' ? check : retire,
                { capture: true, passive: true, signal: events.signal });
            }
          }
          // Covers DOM replacement or layout shifts without a navigation.
          // Bound even a missing host acknowledgement to this guide's life.
          current.idleTimer = setTimeout(retire, 5000);
          current.guideCheck = setInterval(check, 100);
        }
        if (input.action === 'drag' && element) {
          const events = current.dragEvents = new AbortController();
          const owner = element.ownerDocument.defaultView;
          let pointerId = null;
          const follow = event => {
            if ((!event.isTrusted && !runtime.synthetic) || presentation !== current) return;
            if (event.type === 'pointerdown' && event.button === 0) pointerId = event.pointerId;
            if (pointerId === null || event.pointerId !== pointerId) return;
            const point = viewportBoundsOf(element, false, { x: event.clientX, y: event.clientY, width: 0, height: 0 });
            positionFeedback(cursor, svg, point, cursorHotspot.x, cursorHotspot.y);
            lastCursorPoint = point;
            if (event.type === 'pointerup' || event.type === 'pointercancel') events.abort();
          };
          for (const type of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel']) {
            owner.addEventListener(type, follow, { capture: true, signal: events.signal });
          }
        }
        const from = lastCursorPoint || { x: Math.max(0, point.x - 48), y: Math.max(0, point.y - 32) };
        const dx = from.x - point.x, dy = from.y - point.y;
        const reduced = pointerAppearance.reducedMotion || matchMedia('(prefers-reduced-motion: reduce)').matches;
        lastCursorPoint = point;
        if (guide && !reduced && !document.hidden) {
          // A guide already has a verified hotspot. Pulse it in place. A
          // throttled animation callback must not hold up its acknowledgement.
          svg.animate?.([{ opacity: 1 }, { opacity: .55 }, { opacity: 1 }],
            { duration: 620, iterations: 3, easing: 'ease-in-out' });
        } else if (!guide && at && !input.systemPointer && !reduced && !document.hidden && cursor.animate && (dx || dy)) {
          const distance = Math.hypot(dx, dy);
          durationMs = current.fast || input.shortGlide
            ? Math.round(Math.min(145, Math.max(60, 55 + 25 * Math.log2(1 + distance / 85))))
            : Math.min(320, 140 + distance * .18);
          current.status = 'pending';
          const frames = current.fast ? fastPointerFrames(from, point, at, distance)
            : [{ transform: at(from) }, { transform: at(point) }];
          current.animation = cursor.animate(frames, {
            duration: durationMs,
            easing: current.fast ? 'cubic-bezier(.36,0,.22,1)' : 'cubic-bezier(.22,.68,.22,1)',
          });
          current.animation.onfinish = () => { if (current.status === 'pending') current.status = 'arrived'; };
          current.animation.oncancel = () => {
            // A page transition can cancel animations independently of the
            // host. Never retire a newer cursor or a settled pointer.
            if (presentation === current && current.status === 'pending') cancelPresentation(current.id);
          };
        }
      }
    }
    return { durationMs, presentationId: current.id, action: input.action, status: current.status };
  };
  const confirmHighlight = (input) => {
    if (input.action !== 'highlight' || !presentation?.guide || presentation.id !== input.presentationId
        || presentation.status !== 'arrived' || document.hidden || !visibleFeedback(presentation.cursor)
        || (input.guideLabel && !visibleFeedback(presentation.note?.host))) {
      throw new Error('Browser guide is no longer visible');
    }
    const { el } = validateAction(input);
    if (!el || !lastCursorPoint) throw new Error('Browser guide target is no longer available');
    pointerTargetGeometry(el, { ...input, point: lastCursorPoint }, null, false);
    return true;
  };
  const viewportPoint = (point) => {
    if (!point || !Number.isFinite(point.x) || !Number.isFinite(point.y)
      || point.x < 0 || point.y < 0 || point.x >= innerWidth || point.y >= innerHeight) {
      throw new Error('Browser coordinates must be finite CSS pixels inside the observed viewport');
    }
    return { x: point.x, y: point.y };
  };
  // Fast tab sharing can activate only an existing, enabled observed ref.
  // Follow the actual hit through open shadow roots and same-origin frames.
  // Do not guess from overlapping bounding boxes or manufacture new refs.
  const resolveObservedPointer = (input) => {
    if (input.userEpoch !== runtime.userEpoch || input.interactionFingerprint !== interactionFingerprintOf()) {
      throw new Error('stale observation: user or browser state changed');
    }
    const point = viewportPoint(input.point);
    let hit = deepElementFromPoint(document, point.x, point.y);
    if (!hit) throw new Error('No browser control under the pointer');
    confirmCoordinate(input.coordinateFingerprint, point, hit);
    while (hit?.tagName === 'IFRAME') {
      const doc = hit.contentDocument;
      if (!doc?.documentElement) throw new Error('Browser frame is inaccessible');
      const local = pointInOwnerDocument(doc.documentElement, point);
      hit = deepElementFromPoint(doc, local.x, local.y);
    }
    let candidate;
    for (let el = hit; el; el = composedParent(el)) {
      if (privateControl(el) || (el.control && privateControl(el.control))) {
        throw new Error('Complete private inputs manually');
      }
      if (!enabledOf(el)) throw new Error('Browser target is disabled');
      const ref = runtime.refIds.get(el);
      if (ref && runtime.refs.get(ref) === el && isObservable(el)) {
        candidate ??= ref;
        // Keep the actual link/form owner for the host's risk check, even
        // when a nested focusable span has its own observation reference.
        if (el.matches('button,a[href],input,textarea,select,summary')) return ref;
      } else if (el.matches(interactiveSelector)) {
        throw new Error('Browser control was not in the observation');
      }
    }
    if (!candidate) throw new Error('No observed browser control under the pointer');
    return candidate;
  };
  const coordinateTarget = (input, coordinates) => {
    if (input.userEpoch !== runtime.userEpoch) throw new Error('stale observation: user interacted with the page');
    const point = viewportPoint(coordinates);
    let target = deepElementFromPoint(document, point.x, point.y);
    if (!target || target.tagName === 'IFRAME') throw new Error('Observe and use an element ref for a frame target');
    confirmCoordinate(input.coordinateFingerprint, point, target);
    // A screenshot may point at text inside a link or button. Bind the action
    // to that control so native navigation authorization sees its href/form.
    for (let ancestor = target; ancestor; ancestor = composedParent(ancestor)) {
      if (ancestor.matches('a[href],button,input,textarea,select,[role="button"],[role="link"]')) {
        target = ancestor;
        break;
      }
    }
    if (!enabledOf(target) && input.action !== 'highlight') throw new Error('Browser target is disabled');
    return target;
  };
  runtime.resolvePointerTarget = (input, coordinates) => {
    const target = coordinateTarget(input, coordinates);
    let ref = runtime.refIds.get(target);
    if (!ref) { ref = `e_${++runtime.nextRefId}`; runtime.refIds.set(target, ref); }
    runtime.refs.set(ref, target);
    return describe(target, ref);
  };
  const pointerTargetGeometry = (el, input, prepared = null, positionCursor = true) => {
    const targetContext = targetContextFingerprint(el);
    const ownerDocument = el.ownerDocument || document;
    const ownerWindow = ownerDocument.defaultView || window;
    let rect = el.getBoundingClientRect();
    // A ref can be clipped by a scrollable ancestor even inside the window.
    // Explicit points and prepared receipts must retain their observed geometry.
    if (!prepared && !input.point) {
      el.scrollIntoView({ behavior: 'instant', block: 'nearest', inline: 'nearest' });
      rect = el.getBoundingClientRect();
    }
    const viewportBounds = viewportBoundsOf(el, true);
    if (prepared && !input.point && ['x', 'y', 'width', 'height'].some(key => Math.abs(viewportBounds[key] - prepared.bounds[key]) > 4)) {
      throw new Error('stale observation: prepared pointer bounds changed');
    }
    const requestedPoint = input.point ? viewportPoint(input.point) : prepared
      ? viewportPoint({ x: prepared.bounds.x + prepared.bounds.width / 2, y: prepared.bounds.y + prepared.bounds.height / 2 }) : null;
    const point = requestedPoint ? pointInOwnerDocument(el, requestedPoint)
      : { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
    if (point.x < 0 || point.y < 0 || point.x >= ownerWindow.innerWidth || point.y >= ownerWindow.innerHeight) {
      throw new Error('Browser pointer target is outside the viewport');
    }
    const hit = deepElementFromPoint(ownerDocument, point.x, point.y);
    if (!hit || !composedContains(el, hit)) {
      throw new Error('Browser pointer target is covered by another element');
    }
    if (targetContext !== targetContextFingerprint(el)) throw new Error('stale observation: target context changed during preparation');
    if (positionCursor && presentation?.cursor?.isConnected && presentation.id === input.presentationId) {
      const visiblePoint = requestedPoint || { x: viewportBounds.x + viewportBounds.width / 2, y: viewportBounds.y + viewportBounds.height / 2 };
      if (presentation.status === 'pending') {
        presentation.animation?.cancel();
        presentation.status = 'arrived';
      }
      positionFeedback(presentation.cursor, presentation.cursor.firstElementChild, visiblePoint, cursorHotspot.x, cursorHotspot.y);
      lastCursorPoint = visiblePoint;
    }
    return {
      bounds: prepared ? prepared.bounds : requestedPoint ? { ...requestedPoint, width: 0, height: 0 } : viewportBounds,
      targetContext,
      targetRef: input.targetRef,
    };
  };
  runtime.prepareNativePointer = (input, prepared = null) => {
    let el;
    if (prepared) {
      if (input.userEpoch !== runtime.userEpoch) throw new Error('stale observation: user interacted with the page');
      el = runtime.refs.get(input.targetRef);
      if (!el?.isConnected || prepared.targetRef !== input.targetRef
        || (input.observedPoint && resolveObservedPointer(input) !== input.targetRef)
        || (input.coordinateOnly && coordinateTarget(input, input.point) !== el)
        || !enabledOf(el) || targetContextFingerprint(el) !== prepared.targetContext) {
        throw new Error('stale observation: prepared pointer target changed');
      }
    } else ({ el } = validateAction(input));
    if (!el) throw new Error('Browser pointer action requires a target');
    if (input.action === 'set_checked' && checkedStateMatches(el, input)) {
      return { stateMatched: true, verificationBaseline: actionVerificationBaseline() };
    }
    return {
      ...pointerTargetGeometry(el, input, prepared),
      systemViewport: viewportGeometry(),
      verificationBaseline: actionVerificationBaseline(),
    };
  };
  const dragGeometry = (el, end, input) => {
    if (!el || !end) throw new Error('Browser drag requires both source and destination');
    if (el.ownerDocument !== end.ownerDocument) throw new Error('Browser drag endpoints must belong to the same document');
    // Both points must remain visible together; scrolling one endpoint into
    // view can invalidate the other. Never silently drag to shifted pixels.
    const viewportCenter = (element) => { const bounds = viewportBoundsOf(element); return { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 }; };
    const start = pointerTargetGeometry(el, { ...input, point: input.point || viewportCenter(el) });
    // Checking the endpoint must not move the painted cursor before pointerdown.
    const finish = pointerTargetGeometry(end, { ...input, targetRef: input.endRef, point: input.endPoint || viewportCenter(end) }, null, false);
    return { ...start, endBounds: finish.bounds, endRef: finish.targetRef, endContext: finish.targetContext };
  };
  runtime.prepareTrustedDrag = input => {
    const { el, end } = validateAction(input);
    return { ...dragGeometry(el, end, input), systemViewport: viewportGeometry(), verificationBaseline: actionVerificationBaseline() };
  };
  runtime.prepareTrustedText = (input) => {
    const { el } = validateAction(input);
    if (!el) throw new Error('Trusted browser text input requires a target');
    const targetContext = targetContextFingerprint(el);
    const ownerDocument = el.ownerDocument || document;
    const ownerWindow = ownerDocument.defaultView || window;
    const editable = el.isContentEditable
      || el instanceof ownerWindow.HTMLInputElement
      || el instanceof ownerWindow.HTMLTextAreaElement;
    if (!editable) throw new Error('Trusted browser text input requires an editable target');
    el.focus();
    if (typeof el.select === 'function') {
      el.select();
    } else {
      const range = ownerDocument.createRange();
      range.selectNodeContents(el);
      const selection = ownerWindow.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
    }
    if (targetContext !== targetContextFingerprint(el)) throw new Error('stale observation: target context changed during preparation');
    return {
      focused: deepActiveElement(ownerDocument) === el,
      targetContext,
      targetRef: input.targetRef,
      verificationBaseline: actionVerificationBaseline(),
    };
  };
  runtime.prepareTrustedKey = (input) => {
    const { el } = validateAction(input);
    const ownerDocument = el?.ownerDocument || document;
    const target = el || deepActiveElement(ownerDocument) || ownerDocument.body;
    const targetContext = targetContextFingerprint(target);
    target?.focus?.();
    if (targetContext !== targetContextFingerprint(target)) throw new Error('stale observation: target context changed during preparation');
    return {
      focused: deepActiveElement(ownerDocument) === target,
      targetContext,
      targetRef: input.targetRef || runtime.refIds.get(target),
      verificationBaseline: actionVerificationBaseline(),
    };
  };
  runtime.prepareTrustedUpload = (input) => {
    const { el } = validateAction(input);
    return { targetRef: input.targetRef, targetContext: targetContextFingerprint(el), verificationBaseline: actionVerificationBaseline() };
  };
  const scrollSurface = (target, dx, dy) => {
    const doc = target?.ownerDocument || document;
    const view = doc.defaultView;
    for (let node = target; node && node !== doc.scrollingElement; node = composedParent(node)) {
      const style = view.getComputedStyle(node);
      const vertical = dy && /^(auto|scroll|overlay)$/.test(style.overflowY) && node.scrollHeight > node.clientHeight;
      const horizontal = dx && /^(auto|scroll|overlay)$/.test(style.overflowX) && node.scrollWidth > node.clientWidth;
      // At a nested pane's edge the wheel belongs to its ancestor, unless
      // the page explicitly prevents scroll chaining. Move one surface only.
      const canMove = (position, range, delta, reverse) => reverse
        ? (delta > 0 ? position < 0 : position > -range)
        : (delta > 0 ? position < range : position > 0);
      if ((vertical && canMove(node.scrollTop, node.scrollHeight - node.clientHeight, dy, style.flexDirection === 'column-reverse'))
          || (horizontal && canMove(node.scrollLeft, node.scrollWidth - node.clientWidth, dx, style.direction === 'rtl'))) {
        node.scrollBy(dx, dy);
        return;
      }
      if ((vertical && /^(contain|none)$/.test(style.overscrollBehaviorY))
          || (horizontal && /^(contain|none)$/.test(style.overscrollBehaviorX))) return;
    }
    view.scrollBy(dx, dy);
  };
  const pressPortableKey = (target, input) => {
    const doc = target.ownerDocument;
    const realm = doc.defaultView;
    const shiftKey = input.modifiers?.includes('Shift') || false;
    const requested = ({ Esc: 'Escape', Space: ' ', Spacebar: ' ' })[input.key] || input.key;
    const key = shiftKey && /^[a-z]$/.test(requested) ? requested.toUpperCase() : requested;
    if (!['Enter', 'Tab', 'Escape', ' ', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown',
      'Home', 'End', 'PageUp', 'PageDown', 'Backspace', 'Delete'].includes(key) && !/^[a-z0-9]$/i.test(key)) {
      throw new Error(`Unsupported browser key: ${key}`);
    }
    const altKey = input.modifiers?.includes('Alt') || false;
    const ctrlKey = input.modifiers?.includes('Control') || false;
    const metaKey = input.modifiers?.includes('Meta') || false;
    const command = ctrlKey || metaKey || altKey;
    const code = key === ' ' ? 'Space' : /^[a-z]$/i.test(key) ? 'Key' + key.toUpperCase() : /^[0-9]$/.test(key) ? 'Digit' + key : key;
    const send = (node, type) => node.dispatchEvent(new realm.KeyboardEvent(type,
      {key, code, altKey, ctrlKey, metaKey, shiftKey, bubbles:true, cancelable:true, composed:true}));
    const textControl = target instanceof realm.HTMLTextAreaElement || (target instanceof realm.HTMLInputElement
      && ['text', 'search', 'email', 'url', 'tel', 'password', 'number'].includes(target.type));
    const editable = (textControl && !target.readOnly) || target.isContentEditable;
    target.focus({preventScroll:true});
    if (!target.isConnected) throw new Error('Browser key target disappeared on focus');
    const focused = () => target === deepActiveElement(doc);
    const selection = realm.getSelection();
    let release = target;
    try {
      if (!send(target, 'keydown') || !target.isConnected || !focused()) return;
      const edit = (inputType, operation, data = null, extendWord = false) => {
        if (!target.dispatchEvent(new realm.InputEvent('beforeinput', {bubbles:true, composed:true, cancelable:true, inputType, data}))) return;
        if (!focused() || (target.isContentEditable && (!target.contains(selection.anchorNode) || !target.contains(selection.focusNode)))) return;
        if (extendWord && selection.isCollapsed) selection.modify('extend', key === 'Backspace' ? 'backward' : 'forward', 'word');
        doc.execCommand(operation, false, data);
      };
      if (key === 'Tab' && !command) {
        const focusable = interactiveElements().filter(node => node.tabIndex >= 0 && enabledOf(node) && isObservable(node));
        const index = focusable.indexOf(target);
        const next = index < 0 ? (shiftKey ? focusable.length - 1 : 0) : (index + (shiftKey ? -1 : 1) + focusable.length) % focusable.length;
        focusable[next]?.focus();
        release = deepActiveElement(doc) || target;
      } else if (key.toLowerCase() === 'a' && !altKey && !shiftKey && ctrlKey !== metaKey && (textControl || target.isContentEditable)) {
        if (textControl) target.select();
        else selection.selectAllChildren(target);
      } else if ((textControl || target.isContentEditable) && /^(Arrow(Left|Right|Up|Down)|Home|End)$/.test(key)) {
        if (!selection?.modify) throw new Error('Caret navigation is unavailable in this browser');
        const mac = /Mac|iPhone|iPad/.test(realm.navigator.platform);
        const horizontal = key === 'ArrowLeft' || key === 'ArrowRight';
        let direction = ['ArrowLeft', 'ArrowUp', 'Home'].includes(key) ? 'backward' : 'forward';
        let unit;
        if (horizontal) {
          direction = key === 'ArrowLeft' ? 'left' : 'right';
          if (!command) unit = 'character';
          else if (mac && metaKey && !altKey && !ctrlKey) unit = 'lineboundary';
          else if (mac ? altKey && !ctrlKey && !metaKey : ctrlKey && !altKey && !metaKey) unit = 'word';
        } else if (key === 'Home' || key === 'End') {
          if (!command) unit = 'lineboundary';
          else if (ctrlKey && !metaKey && !altKey) unit = 'documentboundary';
        } else if (!command) unit = 'line';
        if (!unit) throw new Error('Unsupported caret navigation shortcut');
        selection.modify(shiftKey ? 'extend' : 'move', direction, unit);
      } else if ((key === 'Backspace' || key === 'Delete') && editable) {
        const mac = /Mac|iPhone|iPad/.test(realm.navigator.platform);
        const word = !metaKey && !shiftKey && (mac ? altKey && !ctrlKey : ctrlKey && !altKey);
        if (command && (!word || !selection?.modify)) return;
        const backward = key === 'Backspace';
        edit('delete' + (word ? 'Word' : 'Content') + (backward ? 'Backward' : 'Forward'), backward ? 'delete' : 'forwardDelete', null, word);
      } else if (command) {
        // Page shortcut handlers received the full chord. Native application and
        // browser shortcuts cannot be reproduced by an untrusted DOM event.
        return;
      } else if (key === 'Enter') {
        if (editable && (target.isContentEditable || target instanceof realm.HTMLTextAreaElement)) {
          const paragraph = target.isContentEditable && !shiftKey;
          edit(paragraph ? 'insertParagraph' : 'insertLineBreak', paragraph ? 'insertParagraph' : 'insertLineBreak');
        } else if (shiftKey) {
          return;
        } else if (target instanceof realm.HTMLAnchorElement || target instanceof realm.HTMLButtonElement
          || ['submit', 'image', 'button', 'reset'].includes(target.type)) target.click();
        else if (textControl && target.form) target.form.requestSubmit();
      } else if (key.length === 1 && editable) {
        edit('insertText', 'insertText', key);
      } else if (key === ' ' && (target instanceof realm.HTMLButtonElement || ['checkbox', 'radio', 'button', 'submit', 'reset'].includes(target.type))) {
        target.click();
      } else if (key === 'Escape') {
        target.blur();
      } else if ((key === 'ArrowDown' || key === 'ArrowUp') && target instanceof realm.HTMLSelectElement) {
        const current = target.selectedIndex;
        target.selectedIndex = Math.max(0, Math.min(target.options.length - 1, current + (key === 'ArrowDown' ? 1 : -1)));
        if (target.selectedIndex !== current) {
          target.dispatchEvent(new realm.Event('input', {bubbles:true}));
          target.dispatchEvent(new realm.Event('change', {bubbles:true}));
        }
      } else if (['Home', 'End', 'PageUp', 'PageDown', ' '].includes(key) && !textControl && !target.isContentEditable) {
        const amount = key === 'Home' ? -doc.documentElement.scrollHeight : key === 'End' ? doc.documentElement.scrollHeight
          : key === 'PageUp' || (key === ' ' && shiftKey) ? -realm.innerHeight : realm.innerHeight;
        scrollSurface(target, 0, amount);
      }
    } finally {
      if (release.isConnected) send(release, 'keyup');
    }
  };
  runtime.act = (input) => {
    const { el, end } = validateAction(input);
    let inputSent = true;
    runtime.synthetic = true;
    try {
      if (input.action === 'move' || input.action === 'hover') hoverAt(el, input, input.point ? pointInOwnerDocument(el, input.point) : centerOf(el));
      else if (input.action === 'click') clickAt(el, input);
      else if (input.action === 'set_checked') {
        if (!checkedStateMatches(el, input)) clickAt(el, input);
        else inputSent = false;
      }
      else if (input.action === 'double_click') {
        clickAt(el, input, 1);
        const point = clickAt(el, input, 2);
        dispatchPointer(el, 'dblclick', input, point, 2);
      } else if (input.action === 'drag') dragBetween(el, end, input);
      else if (input.action === 'type') {
        el.focus();
        const realm = el.ownerDocument?.defaultView || window;
        if (el.isContentEditable) {
          const text = input.text || '';
          const doc = el.ownerDocument;
          const selection = realm.getSelection();
          const range = doc.createRange();
          range.selectNodeContents(el);
          selection.removeAllRanges();
          selection.addRange(range);
          const inputType = text ? 'insertText' : 'deleteContentBackward';
          const event = new realm.InputEvent('beforeinput', { bubbles: true, cancelable: true, composed: true, inputType, data: text || null });
          if (el.dispatchEvent(event) && (text || !selection.isCollapsed)) {
            if (el !== deepActiveElement(doc) || !el.contains(selection.anchorNode) || !el.contains(selection.focusNode)) {
              throw new Error('Editable target changed before text input');
            }
            if (!doc.execCommand(text ? 'insertText' : 'delete', false, text)) throw new Error('Browser editor declined text input');
          }
        } else {
          const prototype = el instanceof realm.HTMLTextAreaElement ? realm.HTMLTextAreaElement.prototype : realm.HTMLInputElement.prototype;
          const setter = Object.getOwnPropertyDescriptor(prototype, 'value')?.set;
          if (setter) setter.call(el, input.text || ''); else el.value = input.text || '';
          el.dispatchEvent(new realm.InputEvent('input', { bubbles: true, inputType: 'insertText', data: input.text || '' }));
          el.dispatchEvent(new realm.Event('change', { bubbles: true }));
        }
      } else if (input.action === 'select') {
        const desired = new Set(requestedSelectOptions(el, input));
        const options = Array.from(el.options);
        if (options.some(option => option.selected !== desired.has(option))) {
          for (const option of options) option.selected = desired.has(option);
          const realm = el.ownerDocument.defaultView || window;
          el.dispatchEvent(new realm.Event('input', { bubbles: true }));
          el.dispatchEvent(new realm.Event('change', { bubbles: true }));
        } else inputSent = false;
      } else if (input.action === 'press') {
        pressPortableKey(el || deepActiveElement(document) || document.body, input);
      } else if (input.action === 'scroll') {
        scrollSurface(el || (input.point && deepElementFromPoint(document, input.point.x, input.point.y)), Number(input.scrollX || 0), Number(input.scrollY || 0));
      }
    } finally { runtime.synthetic = false; }
    return { inputSent };
  };
  const clearOverlay = () => {
    runtime.overlay?.remove();
    runtime.overlay = null;
  };
  const showOverlay = (rect, label) => {
    clearOverlay();
    const overlay = document.createElement('div');
    overlay.style.cssText = `position:fixed;z-index:2147483647;pointer-events:none;left:${rect.x}px;top:${rect.y}px;width:${rect.width}px;height:${rect.height}px;border:2px solid #22d3ee;background:rgba(34,211,238,.12);box-shadow:0 0 0 1px rgba(8,47,73,.7)`;
    if (label) overlay.setAttribute('data-nexa-label', label);
    document.documentElement.appendChild(overlay);
    runtime.overlay = overlay;
  };
  const pickMessageMarker = '__NEXA_BROWSER_PICK_BRIDGE__';
  const pickMessageToken = __NEXA_PICK_TOKEN__;
  const apply = Reflect.apply;
  const nativePostMessage = window.postMessage;
  const nativeStopImmediatePropagation = Event.prototype.stopImmediatePropagation;
  const postPickMessage = (target, message) => {
    apply(nativePostMessage, target, [{ marker: pickMessageMarker, token: pickMessageToken, ...message }, '*']);
  };
  const applyPickMode = (mode) => {
    runtime.pickMode = mode;
    runtime.pendingArtifact = null;
    runtime.regionStart = null;
    clearOverlay();
  };
  const childFrames = () => Array.from(document.querySelectorAll('iframe'))
    .map((frame) => ({ frame, target: frame.contentWindow }))
    .filter(({ target }) => Boolean(target));
  const broadcastPick = (message) => {
    for (const { target } of childFrames()) {
      try { postPickMessage(target, message); } catch (_) {}
    }
  };
  const publishArtifact = (artifact) => {
    applyPickMode(null);
    if (window === window.top) {
      runtime.pendingArtifact = artifact;
      broadcastPick({ kind: 'cancel' });
    } else {
      postPickMessage(window.parent, { kind: 'artifact', artifact });
    }
  };
  runtime.beginPick = (mode) => { applyPickMode(mode); broadcastPick({ kind: 'begin', mode }); };
  runtime.cancelPick = () => { applyPickMode(null); broadcastPick({ kind: 'cancel' }); };
  runtime.takeArtifact = () => { const artifact = runtime.pendingArtifact; runtime.pendingArtifact = null; return artifact; };
  runtime.selectedText = () => String(window.getSelection?.() || '').trim().slice(0, 10000);

  addEventListener('message', (event) => {
    const message = event.data;
    if (!message || message.marker !== pickMessageMarker || message.token !== pickMessageToken) return;
    apply(nativeStopImmediatePropagation, event, []);
    if (event.source === window.parent && window !== window.top) {
      if (message.kind === 'begin') {
        applyPickMode(message.mode);
        broadcastPick({ kind: 'begin', mode: message.mode });
      } else if (message.kind === 'cancel') {
        applyPickMode(null);
        broadcastPick({ kind: 'cancel' });
      }
      return;
    }
    if (message.kind !== 'artifact') return;
    const child = childFrames().find(({ target }) => target === event.source);
    if (!child || !message.artifact) return;
    const artifact = { ...message.artifact };
    if (artifact.bounds) {
      const frameBounds = child.frame.getBoundingClientRect();
      artifact.bounds = {
        ...artifact.bounds,
        x: Number(artifact.bounds.x || 0) + frameBounds.x,
        y: Number(artifact.bounds.y || 0) + frameBounds.y,
      };
    }
    if (window === window.top) {
      applyPickMode(null);
      runtime.pendingArtifact = artifact;
      broadcastPick({ kind: 'cancel' });
    } else {
      postPickMessage(window.parent, { kind: 'artifact', artifact });
    }
  }, true);
  addEventListener('load', (event) => {
    const frame = event.target;
    if (!runtime.pickMode || String(frame?.tagName || '').toUpperCase() !== 'IFRAME') return;
    try { if (frame.contentWindow) postPickMessage(frame.contentWindow, { kind: 'begin', mode: runtime.pickMode }); } catch (_) {}
  }, true);

  addEventListener('pointermove', (event) => {
    if (runtime.pickMode !== 'element') return;
    const target = event.composedPath?.().find((item) => item instanceof Element);
    if (target) showOverlay(target.getBoundingClientRect(), `${roleOf(target)} ${textOf(target)}`);
  }, true);
  addEventListener('pointerdown', (event) => {
    if (presentation?.cursor && event.isTrusted && window.__NEXA_TRUSTED_INPUT_GUARD__?.expects('pointerdown', event)) {
      pulseAt(event.composedPath().find(node => node instanceof Element) || document.documentElement, { x: event.clientX, y: event.clientY });
    }
    if (
      !runtime.synthetic
      && event.isTrusted
      && !window.__NEXA_TRUSTED_INPUT_GUARD__?.expects('pointerdown', event)
    ) {
      presentation?.releaseCursor?.();
      runtime.userEpoch += 1;
    }
    if (runtime.pickMode === 'region') {
      if (!event.isTrusted) return;
      runtime.regionStart = { x: event.clientX, y: event.clientY };
      event.preventDefault(); event.stopImmediatePropagation();
    }
  }, true);
  addEventListener('pointermove', (event) => {
    if (runtime.pickMode !== 'region' || !runtime.regionStart) return;
    const x = Math.min(runtime.regionStart.x, event.clientX);
    const y = Math.min(runtime.regionStart.y, event.clientY);
    showOverlay({ x, y, width: Math.abs(event.clientX - runtime.regionStart.x), height: Math.abs(event.clientY - runtime.regionStart.y) }, 'Selected region');
    event.preventDefault(); event.stopImmediatePropagation();
  }, true);
  addEventListener('pointerup', (event) => {
    if (runtime.pickMode !== 'region' || !runtime.regionStart) return;
    if (!event.isTrusted) return;
    const bounds = { x: Math.min(runtime.regionStart.x, event.clientX), y: Math.min(runtime.regionStart.y, event.clientY), width: Math.abs(event.clientX - runtime.regionStart.x), height: Math.abs(event.clientY - runtime.regionStart.y) };
    publishArtifact({ kind: 'region', capture: 'coordinatesOnly', url: location.href, title: document.title, bounds, userEpoch: runtime.userEpoch });
    event.preventDefault(); event.stopImmediatePropagation();
  }, true);
  addEventListener('click', (event) => {
    if (runtime.pickMode !== 'element') return;
    if (!event.isTrusted) return;
    const target = event.composedPath?.().find((item) => item instanceof Element);
    if (target) {
      const ref = `picked_${Date.now()}`;
      runtime.refs.set(ref, target);
      publishArtifact({ kind: 'element', url: location.href, title: document.title, userEpoch: runtime.userEpoch, ...describe(target, ref) });
    }
    if (!target) runtime.cancelPick();
    event.preventDefault(); event.stopImmediatePropagation();
  }, true);
  addEventListener('keydown', (event) => {
    if (
      !runtime.synthetic
      && event.isTrusted
      && !window.__NEXA_TRUSTED_INPUT_GUARD__?.expects('keydown', event)
    ) {
      presentation?.releaseCursor?.();
      runtime.userEpoch += 1;
    }
    if (event.key === 'Escape' && runtime.pickMode) { runtime.cancelPick(); event.preventDefault(); event.stopImmediatePropagation(); }
  }, true);
  addEventListener('input', (event) => {
    if (
      !runtime.synthetic
      && event.isTrusted
      && !window.__NEXA_TRUSTED_INPUT_GUARD__?.expects('input', event)
    ) {
      runtime.userEpoch += 1;
    }
  }, true);
  addEventListener('wheel', (event) => {
    if (!runtime.synthetic && event.isTrusted && !window.__NEXA_TRUSTED_INPUT_GUARD__?.expects('wheel', event)) {
      presentation?.releaseCursor?.();
      runtime.userEpoch += 1;
    }
  }, true);
  const bridge = Object.freeze({
    viewportGeometry,
    probeAction,
    observe: (options, captureCoordinates, witnessOnly) => runtime.observe(options, captureCoordinates, witnessOnly),
    targetContextFingerprint: (element) => targetContextFingerprint(element),
    frameCoordinateTransform: (frame) => frameCoordinateTransform(frame),
    resolveTargetRef: (ref) => runtime.refs.get(ref) || null,
    setPointerAppearance: (appearance) => runtime.setPointerAppearance(appearance),
    previewAction: (input) => runtime.previewAction(input),
    confirmHighlight,
    dismissHighlight: id => presentation?.guide && presentation.id === id && cancelPresentation(id),
    presentationStatus: (id) => runtime.presentationStatus(id),
    cancelPresentation: (id) => runtime.cancelPresentation(id),
    finishPresentation: (id) => finishPresentation(id),
    beginCapture: (id) => runtime.beginCapture(id),
    captureStatus: (id) => runtime.captureStatus(id),
    endCapture: (id) => runtime.endCapture(id),
    validateAction: (input) => { validateAction(input); return true; },
    resolvePointerTarget: (input, point) => runtime.resolvePointerTarget(input, point),
    resolveObservedPointer,
    prepareTrustedDrag: (input) => runtime.prepareTrustedDrag(input),
    prepareNativePointer: (input, prepared) => runtime.prepareNativePointer(input, prepared),
    prepareTrustedText: (input) => runtime.prepareTrustedText(input),
    prepareTrustedKey: (input) => runtime.prepareTrustedKey(input),
    prepareTrustedUpload: (input) => runtime.prepareTrustedUpload(input),
    act: (input) => runtime.act(input),
    invalidateForUserTakeover: () => runtime.invalidateForUserTakeover(),
    beginPick: (mode) => runtime.beginPick(mode),
    cancelPick: () => runtime.cancelPick(),
    takeArtifact: () => runtime.takeArtifact(),
    selectedText: () => runtime.selectedText(),
  });
  addEventListener('pagehide', () => {
    if (presentation) cancelPresentation(presentation.id);
    lastCursorPoint = null;
  });
  watchNavigation(document);
  Object.defineProperty(window, '__NEXA_BROWSER_RUNTIME__', {
    value: bridge,
    configurable: false,
    enumerable: false,
    writable: false,
  });
})();
