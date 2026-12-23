import { h } from "../dom";
import { openModal } from "../sessions/modal";

export interface Field { label: string; value: string; placeholder: string; mono?: boolean; max?: number; }

/** A small dialog of text fields. `submit` answers with what is wrong, or null, which closes it. */
export function openForm(o: {
  title: string;
  fields: Field[];
  hint: string;
  ok: string;
  submit(values: string[]): string | null;
  /** One more way out, beside Cancel. */
  other?: { label: string; run(): void };
}): void {
  const m = openModal({ title: o.title, width: 440 });
  const inputs = o.fields.map((f) => {
    const i = h("input", { class: "ses-input" + (f.mono ? " ses-mono" : ""), type: "text", placeholder: f.placeholder });
    for (const a of ["autocomplete", "autocapitalize", "autocorrect"]) i.setAttribute(a, "off");
    i.spellcheck = false;
    if (f.max) i.maxLength = f.max;
    i.value = f.value;
    return i;
  });
  const wrong = h("div", { class: "ses-hint docs-wrong" });
  const cancel = h("button", { class: "ses-btn", type: "button" }, "Cancel");
  cancel.addEventListener("click", () => m.close());
  const { other } = o;
  const otherBtn = other ? h("button", { class: "ses-btn docs-form-other", type: "button" }, other.label) : null;
  otherBtn?.addEventListener("click", () => {
    m.close();
    other?.run();
  });
  const form = h(
    "form",
    { class: "docs-form" },
    ...o.fields.map((f, n) => h("label", null, f.label, inputs[n])),
    h("div", { class: "ses-hint" }, o.hint),
    wrong,
    h("div", { class: "docs-form-end" }, otherBtn, cancel, h("button", { class: "ses-btn ses-primary", type: "submit" }, o.ok)),
  );
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const why = o.submit(inputs.map((i) => i.value.trim()));
    if (why) wrong.textContent = why;
    else m.close();
  });
  m.body.appendChild(form);
  m.footer.style.display = "none";
  inputs[0]?.focus();
}
