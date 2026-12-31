/**
 * The finished card as a picture the person can keep or send: drawn on a canvas in this browser, from the words on
 * the card, and handed to the system's share sheet or saved as a file. Nothing is uploaded.
 */

const W = 1200;
const H = 1500;

function wrap(context, text, width) {
  const lines = [];
  let line = "";
  for (const word of text.split(/\s+/).filter(Boolean)) {
    const next = line ? `${line} ${word}` : word;
    if (context.measureText(next).width > width && line) {
      lines.push(line);
      line = word;
    } else line = next;
  }
  if (line) lines.push(line);
  return lines;
}

function star(context, x, y, r) {
  context.beginPath();
  for (let index = 0; index < 8; index++) {
    const radius = index % 2 === 0 ? r : r * 0.32;
    const angle = (Math.PI / 4) * index - Math.PI / 2;
    context.lineTo(x + Math.cos(angle) * radius, y + Math.sin(angle) * radius);
  }
  context.closePath();
  context.fill();
}

const capitalised = (text) => text.replace(/(^|\s)(\p{L})/gu, (_, space, letter) => space + letter.toUpperCase());
const sentence = (text) => text.charAt(0).toUpperCase() + text.slice(1);

/** Draws the card. @returns {Promise<Blob>} a PNG */
export async function drawKeepsake({ name, wish, year }) {
  await document.fonts?.ready;
  const canvas = document.createElement("canvas");
  canvas.width = W;
  canvas.height = H;
  const context = canvas.getContext("2d");
  // The desk, the paper, its rule.
  context.fillStyle = "#17322f";
  context.fillRect(0, 0, W, H);
  context.fillStyle = "#f4ecd9";
  context.fillRect(70, 70, W - 140, H - 140);
  context.strokeStyle = "#cdbd9b";
  context.lineWidth = 3;
  context.strokeRect(100, 100, W - 200, H - 200);
  // Two strips of tape at the corners.
  context.save();
  context.fillStyle = "rgba(217, 154, 26, 0.55)";
  context.translate(150, 95);
  context.rotate(-0.5);
  context.fillRect(-90, -24, 180, 48);
  context.restore();
  context.save();
  context.fillStyle = "rgba(47, 95, 179, 0.4)";
  context.translate(W - 150, 95);
  context.rotate(0.5);
  context.fillRect(-90, -24, 180, 48);
  context.restore();
  // Stars.
  context.fillStyle = "#d99a1a";
  for (const [x, y, r] of [[230, 240, 22], [960, 210, 16], [880, 330, 12], [300, 360, 10], [1010, 420, 8], [190, 470, 7]]) star(context, x, y, r);
  context.textAlign = "center";
  context.fillStyle = "#191a1c";
  context.font = "600 64px Bricolage, sans-serif";
  context.fillText("Happy New Year", W / 2, 290);
  context.fillStyle = "#c8402c";
  context.font = "700 230px Stencil, Impact, sans-serif";
  context.fillText(String(year), W / 2, 520);
  // The wish.
  context.fillStyle = "#5b584f";
  context.font = "700 26px 'Space Mono', monospace";
  context.fillText("MY WISH FOR THE NEW YEAR", W / 2, 640);
  context.fillStyle = "#191a1c";
  let size = 62;
  let lines;
  do {
    context.font = `400 ${size}px Bricolage, sans-serif`;
    lines = wrap(context, `“${sentence(wish)}”`, W - 300);
    size -= 4;
  } while (lines.length * size * 1.3 > 470 && size > 30);
  lines.forEach((line, index) => context.fillText(line, W / 2, 730 + index * (size + 4) * 1.3));
  // The name.
  context.fillStyle = "#5b584f";
  context.font = "700 26px 'Space Mono', monospace";
  context.fillText("FROM", W / 2, 1220);
  context.fillStyle = "#191a1c";
  context.font = "800 74px Bricolage, sans-serif";
  context.fillText(capitalised(name) || "—", W / 2, 1305);
  context.fillStyle = "#5b584f";
  context.font = "400 22px 'Space Mono', monospace";
  context.fillText("Said aloud, heard in my own browser by Symlab Shruti", W / 2, H - 135);
  return new Promise((resolve, reject) => canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("no picture"))), "image/png"));
}

/** Shares the picture where the system can, or saves it. @returns {Promise<"shared"|"saved"|"cancelled">} */
export async function keep(blob, year) {
  const file = new File([blob], `new-year-${year}.png`, { type: "image/png" });
  // A phone shares it; a desk computer saves it.
  if (matchMedia("(pointer: coarse)").matches && navigator.canShare?.({ files: [file] })) {
    try {
      await navigator.share({ files: [file], title: `Happy New Year ${year}` });
      return "shared";
    } catch (error) {
      if (error?.name === "AbortError") return "cancelled";
    }
  }
  const url = URL.createObjectURL(blob);
  const link = Object.assign(document.createElement("a"), { href: url, download: file.name });
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 4000);
  return "saved";
}
