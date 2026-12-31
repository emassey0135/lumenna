// The day to scale, a week's days beside each other, a month's or a quarter's grid of days, a
// year's of months: what the core drew (`ViewModel::drawing`), beside the list of the same rows.
//
// Where everything goes is the core's, as shares of the space; this only puts it there. It is a
// second way to see the list and never to reach it, so it is hidden from a screen reader and out of
// the tab order: a click takes its row in hand, where focus then is, a double click opens it, and a
// right-click opens its menu. A block dragged is drawn as the core works it out (`dragged`) and
// moved once it is let go of; Escape leaves it where it was. A finger scrolls, and drags only the
// block already in hand.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { CSSProperties, PointerEvent } from "react";
import { BoxLook, core, Grip } from "./core";
import type { Drawing, DrawnBox, Swatch } from "./core";
import { keyOn, rowShown } from "./actions";
import { EmojiMark } from "./Emoji";
import { SwatchMark } from "./Swatch";
import { focusList, send } from "./session";

const LOOKS: Record<BoxLook, string> = {
  [BoxLook.Block]: "block",
  [BoxLook.Travel]: "travel",
  [BoxLook.Free]: "free",
  [BoxLook.Task]: "task",
  [BoxLook.Cell]: "cell",
};

/** How far a pointer goes before a press is a drag, in pixels. */
const SLACK = 4;
/** How near the edge of what shows a drag scrolls it on, in pixels. */
const EDGE = 24;

/** A share of the space, as the page writes it. */
const percent = (share: number) => `${share * 100}%`;
const placed = (of: { left: number; top: number; width: number; height: number }, swatch?: Swatch | null) =>
  ({
    left: percent(of.left),
    top: percent(of.top),
    width: percent(of.width),
    height: percent(of.height),
    ...(swatch && { "--colour": `light-dark(${swatch.light}, ${swatch.dark})` }),
  }) as CSSProperties;

/** A block pressed, by its place among the boxes. */
interface Press {
  at: number;
  box: DrawnBox;
  grip: Grip;
  /** Where the pointer is down the page, and how far down the drawing it was as it pressed. */
  y: number;
  from: number;
  dragging: boolean;
}

export function Timeline(props: { drawing: Drawing | null; onMenu: (key: string) => void }) {
  const { drawing } = props;
  const scroller = useRef<HTMLDivElement>(null);
  const space = useRef<HTMLDivElement>(null);
  const press = useRef<Press | null>(null);
  /** Counted: a drag's answer that comes after a later one is passed over. */
  const asked = useRef(0);
  /** Whether the press just let go of was a drag, whose click is none. */
  const dropped = useRef(false);
  // The block being dragged, drawn in place of the one at `at`.
  const [ghost, setGhost] = useState<{ at: number; box: DrawnBox } | null>(null);
  const shows = drawing?.shows;

  // Another day, or the first: where the core opens it. Else it stays as the person scrolled it.
  useLayoutEffect(() => {
    if (scroller.current && space.current && drawing) scroller.current.scrollTop = drawing.openAt * space.current.clientHeight;
  }, [shows]);

  const letGo = () => {
    press.current = null;
    asked.current++;
    setGhost(null);
  };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !press.current?.dragging) return;
      event.preventDefault();
      event.stopPropagation();
      dropped.current = true;
      letGo();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  if (!drawing) return null;

  /** How far down the drawing `y` of the page is, as a share of it. */
  const down = (y: number) => {
    const all = space.current!.getBoundingClientRect();
    return (y - all.top) / all.height;
  };
  /** Draws the block pressed as it is with the pointer where it is now, and says how that is. */
  const drag = async (pressed: Press): Promise<DrawnBox | null> => {
    const turn = ++asked.current;
    const box = await core.dragged(pressed.box, pressed.grip, down(pressed.y) - pressed.from, drawing.twelveHour);
    if (turn !== asked.current) return null;
    setGhost({ at: pressed.at, box });
    return box;
  };
  /** The pointer or the page moved in a drag. Near an edge it scrolls on, which comes back here. */
  const follow = () => {
    const pressed = press.current;
    if (!pressed?.dragging) return;
    void drag(pressed);
    const { top, bottom } = scroller.current!.getBoundingClientRect();
    if (pressed.y > bottom - EDGE) scroller.current!.scrollTop += EDGE / 4;
    else if (pressed.y < top + EDGE) scroller.current!.scrollTop -= EDGE / 4;
  };

  const onDown = (event: PointerEvent, at: number, box: DrawnBox, grip: Grip) => {
    if (event.button !== 0 || (event.pointerType === "touch" && !box.taken)) return;
    if (!(grip === Grip.End ? box.stretches : box.moves)) return;
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    press.current = { at, box, grip, y: event.clientY, from: down(event.clientY), dragging: false };
  };
  const onMove = (event: PointerEvent) => {
    const pressed = press.current;
    if (!pressed) return;
    if (!pressed.dragging && Math.abs(event.clientY - pressed.y) <= SLACK) return;
    pressed.dragging = true;
    pressed.y = event.clientY;
    follow();
  };
  const onUp = async () => {
    const pressed = press.current;
    press.current = null;
    if (!pressed?.dragging) return;
    dropped.current = true;
    const box = await drag(pressed);
    if (box?.block) await send({ tag: "MoveBlock", block: box.block, grip: pressed.grip, start: box.start, end: box.end });
    if (!press.current) letGo();
  };

  /** What a click, a double click and a right-click on what stands for the row `key` do. */
  const standsFor = (key: string) =>
    key !== "" && {
      onClick: () => {
        if (!dropped.current) void send({ tag: "Focus", value0: key }).then(focusList);
      },
      onDoubleClick: () => {
        if (!dropped.current) void send(keyOn(rowShown(key), "open"));
      },
      onContextMenu: (event: { preventDefault: () => void }) => {
        event.preventDefault();
        props.onMenu(key);
      },
    };

  const draw = (given: DrawnBox, at: number) => {
    const box = ghost?.at === at ? ghost.box : given;
    const marks = [LOOKS[box.look], box.faded && "faded", box.today && "today", box.held && "held", ghost?.at === at && "dragged", box.moves && "moves", box.taken && "taken"];
    return (
      <div
        key={at}
        className={marks.filter(Boolean).join(" ")}
        style={placed(box, box.swatch)}
        {...standsFor(box.key)}
        onPointerDown={(event) => onDown(event, at, given, Grip.Whole)}
      >
        {box.title !== "" && (
          <div className="what">
            <EmojiMark emoji={box.emoji} />
            <span>{box.title}</span>
          </div>
        )}
        {box.detail !== "" && <div>{box.detail}</div>}
        {box.lines.map((line, index) => (
          <div key={index}>
            <SwatchMark swatch={line.swatch} />
            <EmojiMark emoji={line.emoji} />
            {line.text}
          </div>
        ))}
        {box.stretches && <div className="end" onPointerDown={(event) => onDown(event, at, given, Grip.End)} />}
      </div>
    );
  };

  return (
    <div
      className={drawing.columns.length > 0 ? "timeline wide" : "timeline"}
      aria-hidden="true"
      ref={scroller}
      // A browser puts what scrolls in the tab order by itself.
      tabIndex={-1}
      // Focus is the list's, never this one's.
      onMouseDown={(event) => event.preventDefault()}
      onScroll={follow}
      // What a click after a drag was ignored for is over with the next press, wherever it is.
      onPointerDownCapture={() => {
        dropped.current = false;
      }}
      onPointerMove={onMove}
      onPointerUp={() => void onUp()}
      onPointerCancel={letGo}
    >
      {(drawing.columns.length > 0 || drawing.bannerLines > 0) && (
        <>
          <div className="margin head" />
          <div className="head">
            {drawing.columns.length > 0 && (
              <div className="titles">
                {drawing.columns.map((column, index) => (
                  <div
                    key={index}
                    className={["column", column.today && "today", column.held && "held"].filter(Boolean).join(" ")}
                    style={{ width: percent(column.width) }}
                    {...standsFor(column.key)}
                  >
                    {column.title}
                  </div>
                ))}
              </div>
            )}
            {drawing.bannerLines > 0 && (
              <div className="banner" style={{ height: `${drawing.bannerLines * 1.6}em` }}>
                {drawing.banner.map((box, index) => (
                  <div
                    key={index}
                    className={[LOOKS[box.look], box.faded && "faded", box.held && "held"].filter(Boolean).join(" ")}
                    style={placed(box, box.swatch)}
                    {...standsFor(box.key)}
                  >
                    <EmojiMark emoji={box.emoji} />
                    {box.title}
                  </div>
                ))}
              </div>
            )}
          </div>
        </>
      )}
      {/* As wide as the widest of its marks, which are each written where they stand. */}
      <div className="margin">
        {drawing.marks.map((mark, index) => (
          <div key={index}>
            <span className={mark.line ? "mark across" : "mark"} style={{ top: percent(mark.top) }}>
              {mark.title}
            </span>
            {mark.title}
          </div>
        ))}
      </div>
      <div className="space" ref={space} style={{ minHeight: `${drawing.lines * 1.3}em` }}>
        {drawing.marks.map((mark, index) => mark.line && <div key={index} className="hour" style={{ top: percent(mark.top) }} />)}
        {drawing.columns.slice(1).map((column, index) => (
          <div key={index} className="edge" style={{ left: percent(column.left) }} />
        ))}
        {drawing.boxes.map(draw)}
        {drawing.now && <div className="now-line" style={{ left: percent(drawing.now.left), width: percent(drawing.now.width), top: percent(drawing.now.top) }} />}
      </div>
    </div>
  );
}
