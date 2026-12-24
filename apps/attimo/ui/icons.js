"use strict";
// 8-bit symbols, one character per pixel.
const ICONS = {
  logo: "....##....|....##....|...##.....|...##.##..|..##..##..|..##...##.|.##....##.|.##.....##|##......##|##......##",
  back: "....#.....|...##.....|..##......|.#########|.#########|..##......|...##.....|....#.....",
  next: ".....#....|.....##...|......##..|#########.|#########.|......##..|.....##...|.....#....",
  gear: "....##....|.#.####.#.|.########.|..##..##..|###....###|###....###|..##..##..|.########.|.#.####.#.|....##....",
  min: "..........|..........|..........|..........|.########.|..........|..........|..........",
  close: "#......#|.#....#.|..#..#..|...##...|...##...|..#..#..|.#....#.|#......#",
  play: "##......|####....|######..|########|########|######..|####....|##......",
  pause: "###..###|###..###|###..###|###..###|###..###|###..###|###..###|###..###",
  star: "....##....|....##....|...####...|##########|.########.|..######..|..######..|.###..###.|.##....##.",
  folder: "####......|##########|##########|##########|##########|##########|##########",
  trash: "...####...|##########|..........|.########.|.##.##.##.|.##.##.##.|.##.##.##.|.##.##.##.|.########.",
};
function draw(node, name, px = 2) {
  if (node.icon === name) return;
  node.icon = name;
  const rows = ICONS[name].split("|"), w = rows[0].length, h = rows.length, ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg"), path = document.createElementNS(ns, "path");
  for (const [k, v] of [["viewBox", `0 0 ${w} ${h}`], ["width", w * px], ["height", h * px], ["shape-rendering", "crispEdges"], ["aria-hidden", "true"]]) svg.setAttribute(k, v);
  path.setAttribute("fill", "currentColor");
  path.setAttribute("d", rows.flatMap((r, y) => [...r.matchAll(/#+/g)].map((m) => `M${m.index} ${y}h${m[0].length}v1h-${m[0].length}z`)).join(""));
  svg.append(path);
  node.replaceChildren(svg);
}
for (const node of document.querySelectorAll("[data-icon]")) draw(node, node.dataset.icon);
