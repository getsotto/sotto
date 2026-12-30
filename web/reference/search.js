// All links already work without scripting. Keep the search term in this tab,
// out of URLs, storage and network requests.
(() => {
  const controls = document.querySelector("[data-filter]");
  const input = controls.querySelector("input");
  const status = controls.querySelector("[role=status]");
  const normalise = (text) => text.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();
  const groups = Array.from(document.querySelectorAll("[data-group]"), (group) => ({
    group,
    details: group.querySelector("details"),
    items: Array.from(group.querySelectorAll("[data-terms]"), (item) => ({
      item,
      text: normalise(item.textContent + " " + item.dataset.terms),
    })),
  }));
  let filtering = false;
  function filter() {
    const terms = normalise(input.value).split(/\s+/).filter(Boolean);
    const active = terms.length > 0;
    // Prefer contiguous commands. A search for "sotto env current" should
    // not match three unrelated words in an installation answer.
    const phrase = terms.join(" ");
    const exact = terms.length > 1 && groups.some(({ items }) => items.some(({ text }) => text.includes(phrase)));
    let total = 0;
    for (const entry of groups) {
      const { group, details, items } = entry;
      let matches = 0;
      for (const { item, text } of items) {
        item.hidden = exact ? !text.includes(phrase) : !terms.every((term) => text.includes(term));
        if (!item.hidden) matches++;
      }
      group.hidden = !matches;
      if (details) {
        if (active && !filtering) entry.wasOpen = details.open;
        if (active) details.open = matches > 0;
        else if (filtering) details.open = entry.wasOpen;
        details.querySelector("[data-count]").textContent = matches;
      }
      total += matches;
    }
    filtering = active;
    status.textContent = !active ? "" : total ? status.dataset.matches + " · " + total : status.dataset.empty;
  }
  input.addEventListener("input", filter);
  window.addEventListener("pageshow", filter);
  controls.hidden = false;
  filter();
})();
