// What PHP# would hold: one mount function, which names no framework.
export function place(element, renderer, Component) {
  element.setAttribute("ssr", "");
  const draw = renderer(element);
  return {
    update: (props, slots = {}) => draw(Component, props, slots, { client: "only" }),
    remove: () => element.dispatchEvent(new CustomEvent("astro:unmount")),
  };
}
