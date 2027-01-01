// What stands between a page's program and its packages from npm: it calls their functions, keeps the objects the
// program holds, and draws their components. An app with no such package has none of it.
const plain = (value) => {
  const of = Object.getPrototypeOf(value);
  return of === null || of === Object.prototype;
};

/** Gives what the program imports to call `modules`, the packages by their names, and draws with `kits`. */
export const bridge = (modules, kits) => (page) => {
  // The objects the program holds, by number.
  const objects = [undefined];
  const numbers = new Map();
  const hold = (object) => {
    let number = numbers.get(object);
    if (!number) {
      number = objects.push(object) - 1;
      numbers.set(object, number);
    }
    return number;
  };

  const day = (date) => {
    const part = (number, size) => `${number}`.padStart(size, '0');
    return `${part(date.getFullYear(), 4)}-${part(date.getMonth() + 1, 2)}-${part(date.getDate(), 2)}`;
  };
  const text = (value, date) =>
    JSON.stringify(value, function (key, given) {
      const held = this[key];
      if (held instanceof Date) return Number.isNaN(held.getTime()) ? null : date(held);
      if (held instanceof Map) return Object.fromEntries(held);
      if (held instanceof Set) return [...held];
      if (typeof held === 'bigint') return `${held}`;
      if (held && typeof held === 'object' && !Array.isArray(held) && !plain(held)) return { jsObject: hold(held) };
      return given;
    }) ?? 'null';
  // A date is a day or a moment, as the program reads it, so a text that holds one has both forms.
  const encode = (value) => {
    let dated = false;
    const days = text(value, (date) => {
      dated = true;
      return day(date);
    });
    return dated ? `${days}\t${text(value, (date) => date.toISOString())}` : days;
  };
  const callbacks = new Map();
  const callback = (number, takes, gives) => {
    let run = callbacks.get(number);
    if (!run) {
      run = (...given) => {
        page.give(new TextEncoder().encode([...takes].map((kind, at) => (kind === 'o' && given[at] ? `{"jsObject":${hold(given[at])}}` : encode(given[at]))).join('\n')));
        gave = undefined;
        page.program.sharp_call(number, !gives);
        return gave === undefined ? undefined : decode(gave);
      };
      callbacks.set(number, run);
    }
    return run;
  };
  const decode = (json) =>
    JSON.parse(json, (_, value) => {
      if (!value || typeof value !== 'object' || Array.isArray(value)) return value === null ? undefined : value;
      if ('jsObject' in value) return objects[value.jsObject];
      if ('jsFunction' in value) return callback(value.jsFunction, value.takes, value.gives);
      if ('jsMoment' in value) return new Date(value.jsMoment);
      if ('jsDay' in value) {
        const [year, month, date] = value.jsDay.split('-').map(Number);
        return new Date(year, month - 1, date);
      }
      return value;
    });
  let gave;

  // `o react#useful` keeps what the function gives as an object, and `d 12.parse` reads what the object's method gives.
  const call = (asked) => {
    const line = asked.indexOf('\n');
    const [, kind, target, name] = /^(\w+) (.*?)[#.]([^#.]*)$/.exec(asked.slice(0, line));
    const given = decode(asked.slice(line + 1));
    const [from, part] = target.split(/#(?=[^#]*$)/);
    const owner = /^\d+$/.test(target) ? objects[target] : part ? modules[from][part] : modules[from];
    const member = name ? owner[name] : owner;
    let result;
    if (kind[0] === 'g') result = member;
    else if (kind === 'n') result = new member(...given);
    else result = name ? member.apply(/^\d+$/.test(target) ? owner : undefined, given) : member(...given);
    return [kind, result];
  };
  const answered = (kind, result) => {
    if (kind === 'v' || result === undefined || result === null) return 'null';
    return kind === 'o' || kind === 'n' || kind === 'go' ? `${hold(result)}` : encode(result);
  };
  const failed = (error) => `!${error?.message ?? error}`;

  // The parts of an island are PHP#'s, so they leave it to the framework, which gives each a place where it draws it.
  const parts = (island) => {
    if (!island.parts) {
      island.parts = [...island.children].filter((child) => child.localName === 'sharp-part');
      for (const part of island.parts) part.remove();
    }
    return island.parts.filter((part) => [...part.childNodes].some((node) => node.nodeType !== 3 || node.data));
  };
  const tag = (island) => {
    const name = island.getAttribute('name');
    const component = island.kit.tags[name];
    if (!component) throw new Error(`${name} is not in the package`);
    return component;
  };
  // The attributes its tag has beside the component's own props, which a component hands on to its element.
  const handed = (island) => {
    const props = {};
    for (const { name, value } of [...island.attributes]) {
      if (/^(kit|name|style|ssr|id)$/.test(name)) continue;
      props[name] = value;
    }
    // Two elements would have the one id.
    if (island.id) {
      island.handedId = island.id;
      island.removeAttribute('id');
    }
    if (island.handedId) props.id = island.handedId;
    return props;
  };
  const filled = (island) => {
    const props = { ...handed(island), ...island.held };
    for (const part of parts(island)) {
      const name = part.getAttribute('name');
      props[name === 'default' ? 'children' : name] = inside(island, part);
    }
    return props;
  };
  const draw = (island) => {
    const { kit } = island;
    const component = tag(island);
    if (kit.jsx) {
      island.show(Host, { tree: () => kit.jsx(component, filled(island)) }, {}, { client: 'only' });
      return;
    }
    const slots = {};
    for (const part of parts(island)) {
      slots[part.getAttribute('name')] = `<sharp-part data-of="${hold(part)}"></sharp-part>`;
    }
    island.show(component, { ...handed(island), ...island.held }, slots, { client: 'only' });
  };
  const Host = (props) => props.tree();

  // What a part holds, as the framework's own nodes where components of it stand in there, which then share one tree.
  const islands = (node, kit) =>
    (node.localName === 'sharp-island' && node.getAttribute('kit') === kit.name) ||
    [...node.querySelectorAll('sharp-island')].some((held) => held.getAttribute('kit') === kit.name);
  const place = (kit, node) => {
    const number = hold(node);
    // The page moved the node, so it is the page's again until it stands in the component.
    places.get(number)?.take(node);
    return kit.jsx('sharp-part', { 'data-of': number }, `${number}`);
  };
  const places = new Map();
  const inside = (island, part) => {
    const { kit } = island;
    // A component that gives its own props to what it holds needs that element, and not the place of one.
    const given = island.held.asChild;
    if (!given && !islands(part, kit)) return place(kit, part);
    const nodes = (parent, mirrored) => {
      const drawn = [];
      for (const held of parent.childNodes) {
        const node = held.$of ?? held;
        if (node.nodeType === 3) {
          if (node.data) drawn.push(node.data);
        } else if (node.nodeType !== 1) {
          continue;
        } else if (node.localName === 'sharp-island' && node.getAttribute('kit') === kit.name) {
          node.kit = kit;
          drawn.push(kit.jsx(tag(node), filled(node), `${hold(node)}`));
        } else if (!mirrored && !islands(node, kit)) {
          drawn.push(place(kit, node));
        } else {
          const props = {};
          for (const { name, value } of node.attributes) {
            if (name !== 'style') props[{ class: 'className', for: 'htmlFor' }[name] ?? name] = value;
          }
          const style = node.getAttribute('style');
          props.ref = (shown) => {
            if (!shown) return;
            if (style) shown.style.cssText = style;
            shown.$sharp = node.$sharp;
          };
          const children = nodes(node, false);
          if (children.length) props.children = children;
          drawn.push(kit.jsx(node.localName, props, `${hold(node)}`));
        }
      }
      return drawn;
    };
    const drawn = nodes(part, given);
    return drawn.length === 1 ? drawn[0] : drawn;
  };

  const shown = new Set();
  class Island extends HTMLElement {
    held = {};
    set props(json) {
      this.held = decode(json);
      this.update();
    }
    connectedCallback() {
      this.style.display = 'contents';
      // What the page gave it before it was one.
      if (Object.hasOwn(this, 'props')) {
        const { props } = this;
        delete this.props;
        this.props = props;
      }
      parts(this);
      this.update();
    }
    disconnectedCallback() {
      queueMicrotask(() => {
        if (this.isConnected || !this.show) return;
        this.dispatchEvent(new CustomEvent('astro:unmount'));
        this.show = undefined;
        shown.delete(this);
      });
    }
    update() {
      if (this.waits) return;
      this.waits = true;
      queueMicrotask(async () => {
        try {
          this.kit ??= await kits[this.getAttribute('kit')]();
          this.waits = false;
          if (!this.isConnected) return;
          if (!this.show) {
            this.setAttribute('ssr', '');
            this.show = this.kit.draw(this);
            this.given = JSON.stringify(handed(this));
            shown.add(this);
          }
          draw(this);
        } catch (error) {
          this.waits = false;
          console.error(error);
        }
      });
    }
  }
  // Where the framework keeps an element for what PHP# draws.
  class Part extends HTMLElement {
    connectedCallback() {
      this.style.display = 'contents';
      const number = Number(this.dataset.of);
      if (!number) return;
      places.set(number, this);
      this.take(objects[number]);
    }
    disconnectedCallback() {
      if (places.get(Number(this.dataset.of)) === this) places.delete(Number(this.dataset.of));
    }
    take(node) {
      if (node.parentNode === this) return;
      if (node.localName === 'sharp-part') node.style.display = 'contents';
      else if (!node.$stand && node.parentNode) {
        const stand = document.createComment('');
        stand.$of = node;
        node.$stand = stand;
        node.replaceWith(stand);
      }
      this.replaceChildren(node);
    }
  }

  return {
    // The program's nodes have their numbers, so the components may move what stands in them.
    ready: () => {
      if (customElements.get('sharp-part')) return;
      customElements.define('sharp-part', Part);
      customElements.define('sharp-island', Island);
    },
    // What stands in a component of a framework changed with the page.
    changed: () => {
      for (const island of shown) {
        const given = JSON.stringify(handed(island));
        if (given !== island.given || island.parts.some((part) => islands(part, island.kit)) || island.held.asChild) {
          island.given = given;
          island.update();
        }
      }
    },
    imports: {
      ask: (at, length) => {
        let answer;
        try {
          answer = answered(...call(page.read(at, length)));
        } catch (error) {
          answer = failed(error);
        }
        return page.give(new TextEncoder().encode(answer));
      },
      wait_for: async (number, at, length) => {
        const asked = page.read(at, length);
        let answer;
        try {
          const [kind, result] = call(asked);
          answer = answered(kind, await result);
        } catch (error) {
          answer = failed(error);
        }
        page.give(new TextEncoder().encode(answer));
        page.program.sharp_answer(number);
      },
      gives: (at, length) => {
        gave = page.read(at, length);
      },
      element: (node) => hold(page.nodes[node]),
    },
  };
};
