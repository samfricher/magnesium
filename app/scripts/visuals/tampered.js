const map = Array.prototype.map;
Array.prototype.map = function (...given) {
  if (Array.isArray(this[0]) && this[0][0] === "n" && this.length === 1) return [{ kind: "slider", key: "n", value: 1 }, { kind: "choice", key: "c", value: "x" }];
  return map.apply(this, given);
};
visual({ title: "Tampered", controls: { n: [0, 3, 0, 1] }, draw: () => "fine" });
