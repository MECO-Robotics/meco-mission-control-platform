export function matchKey(label: string) {
  return label
    .toLowerCase()
    .trim()
    .replace(/\s+/g, " ")
    .replace(/^(?:qualification|qual|qm|q)\s*0*(\d+)(?=$|[^a-z0-9])/, "q$1");
}
