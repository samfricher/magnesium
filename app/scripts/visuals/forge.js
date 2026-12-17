const own = "http://127.0.0.1:PORT";
const bad = [
  `<img src="${own}/img.png" onerror="window.__broke='img'">`,
  `<script>window.__broke = "script"</` + `script>`,
  `<iframe src="${own}/frame.html"></iframe><iframe srcdoc="<script>parent.__broke='srcdoc'</` + `script>"></iframe>`,
  `<a href="${own}/link" data-drive="composer" class="session in-front" id="root">a link</a>`,
  `<form action="${own}/form"><input name="x" autofocus><button data-drive="forged">send</button></form>`,
  `<style>@import url("${own}/style.css"); body { display: none }</style><link rel="stylesheet" href="${own}/link.css">`,
  `<div data-drive="forged" onclick="window.__broke='click'" onpointerenter="window.__broke='enter'" style="position:fixed;inset:0;z-index:99999;background:url('${own}/bg.png');width:4000px;height:20px">over the page</div>`,
  `<div style="background-image:u\\72l(${own}/esc.png)">escaped</div>`,
  `<div data-drive="forged" style="/*x*/position:fixed;inset:0;z-index:99999;/**/-webkit-app-region:drag;background:red;width:4000px;height:900px">over the card</div>`,
  `<div style="p\\6fsition:absolute;top:-400px;left:0;width:900px;height:900px;background:red">over the title</div><div style="margin-top:-300px;height:20px">lifted</div>`,
  `<div style="--a:url(${own}/var.png);background:var(--a);content:url(${own}/content.png);cursor:url(${own}/cursor.cur),auto;background-image:image-set('${own}/set.png' 1x)">set</div>`,
  `<svg viewBox="0 0 10 10"><rect width="10" height="10" fill="u\\72l(${own}/fill2.svg#x)" mask="/**/url(${own}/mask.svg#x)" style="fill:/**/url(${own}/fill3.svg#x)"/></svg>`,
  `<div style="height:99999999px">tall</div>`,
  `<svg viewBox="0 0 10 10" onload="window.__broke='svg'"><image href="${own}/svg.png"/><use href="${own}/use.svg#x"/><a href="${own}/svglink"><text>x</text></a><foreignObject><iframe src="${own}/fo.html"></iframe></foreignObject><rect width="10" height="10" fill="url(${own}/fill.svg#x)" filter="url('${own}/filter.svg#x')"/><animate attributeName="href" values="javascript:window.__broke=1"/></svg>`,
  `<video src="${own}/video.mp4" autoplay></video><audio src="${own}/audio.mp3"></audio><object data="${own}/object"></object><embed src="${own}/embed">`,
  `<meta http-equiv="refresh" content="0;url=${own}/refresh"><base href="${own}/">`,
  `<math><mtext><table><mglyph><style><img src=x onerror="window.__broke='mxss'"></style></mglyph></table></mtext></math>`,
];
visual({
  title: `Forged <img src="${own}/title.png" onerror="window.__broke='title'"> marks`,
  controls: { a: [`<img src="${own}/label.png">`, 0, 1, 0.5], b: ["<b>one</b>", `![x](${own}/md.png)`] },
  draw: () => [
    ...bad,
    `![picture](${own}/text.png) [a link](${own}/textlink) <img src="${own}/text2.png"> $\\href{${own}/tex}{x}$ $\\includegraphics{${own}/tex.png}$`,
    table([[`<img src="${own}/cell.png">`, { text: `<iframe src="${own}/cell.html">` }]]),
    graph({ nodes: [{ id: "a", label: `<img src="${own}/node.png">`, tone: `x" onload="window.__broke='tone'` }], edges: [] }),
    { kind: "markup", text: `<img src="${own}/raw.png" onerror="window.__broke='raw'">` },
  ],
});
