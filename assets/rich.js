'use strict';

function calculate(input) {
  if (input.length > 256) throw new Error('Expression is too long');
  let pos = 0;
  const space = () => { while (/\s/.test(input[pos] || '') && pos < input.length) pos++; };
  const take = (ch) => { space(); if (input[pos] !== ch) return false; pos++; return true; };
  const finite = (value) => { if (!Number.isFinite(value)) throw new Error('Result is not finite'); return value; };
  function factor() {
    if (take('+')) return factor();
    if (take('-')) return finite(-factor());
    if (take('(')) {
      const value = expression();
      if (!take(')')) throw new Error('Missing closing parenthesis');
      return value;
    }
    space();
    const match = input.slice(pos).match(/^(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?/i);
    if (!match) throw new Error('Enter a valid expression');
    pos += match[0].length;
    return finite(Number(match[0]));
  }
  function term() {
    let value = factor();
    for (;;) {
      if (take('*')) value = finite(value * factor());
      else if (take('/')) { const divisor = factor(); if (divisor === 0) throw new Error('Cannot divide by zero'); value = finite(value / divisor); }
      else return value;
    }
  }
  function expression() {
    let value = term();
    for (;;) {
      if (take('+')) value = finite(value + term());
      else if (take('-')) value = finite(value - term());
      else return value;
    }
  }
  const value = expression();
  space();
  if (pos !== input.length) throw new Error('Enter a valid expression');
  return value;
}

if (typeof module !== 'undefined') module.exports = { calculate };
if (typeof document !== 'undefined') {
  document.querySelectorAll('[data-rich-calculator]').forEach((card) => {
    const input = card.querySelector('[data-calc-expression]');
    const output = card.querySelector('.rich-value');
    const status = card.querySelector('[data-calc-status]');
    let result = null;
    const run = () => {
      try { result = calculate(input.value); output.textContent = String(result); status.textContent = ''; }
      catch (error) { result = null; status.textContent = error.message; }
    };
    input.addEventListener('input', () => { result = null; status.textContent = ''; });
    input.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); run(); } });
    card.querySelector('[data-calc-use]').addEventListener('click', () => {
      if (result === null) run();
      if (result !== null) { input.value = String(result); input.focus(); }
    });
    card.querySelectorAll('[data-calc-key]').forEach((button) => button.addEventListener('click', () => {
      const key = button.dataset.calcKey;
      if (key === '=') { run(); return; }
      if (key === 'C') input.value = '';
      else if (key === '⌫') input.setRangeText('', Math.max(0, input.selectionStart - (input.selectionStart === input.selectionEnd ? 1 : 0)), input.selectionEnd, 'end');
      else if (input.value.length - (input.selectionEnd - input.selectionStart) < 256) input.setRangeText(key, input.selectionStart, input.selectionEnd, 'end');
      result = null; status.textContent = ''; input.focus();
    }));
  });

  document.querySelectorAll('[data-rich-conversion]').forEach((card) => {
    const amount = card.querySelector('[data-conversion-amount]');
    const from = card.querySelector('[data-conversion-from]');
    const to = card.querySelector('[data-conversion-to]');
    const difference = card.querySelector('[data-conversion-difference]');
    const output = card.querySelector('.rich-value');
    const status = card.querySelector('[data-conversion-status]');
    const update = () => {
      const source = from.selectedOptions[0].dataset;
      const target = to.selectedOptions[0].dataset;
      const number = Number(amount.value);
      const result = (number + (difference.checked ? 0 : Number(source.offset))) * Number(source.scale) / Number(target.scale) - (difference.checked ? 0 : Number(target.offset));
      if (!amount.value || !Number.isFinite(result)) { status.textContent = 'Enter a finite amount'; return; }
      output.textContent = `${Number(result.toPrecision(12))} ${to.value}`;
      status.textContent = '';
    };
    [amount, from, to, difference].forEach((control) => control.addEventListener('input', update));
  });

  document.querySelectorAll('[data-rich-color]').forEach((card) => {
    const picker = card.querySelector('input[type="color"]');
    const hex = card.querySelector('[data-color-hex]');
    const output = card.querySelector('.rich-value');
    const rgb = card.querySelector('[data-color-rgb]');
    const status = card.querySelector('[data-color-status]');
    const update = (value) => {
      if (!/^#[\da-f]{3}(?:[\da-f]{3})?$/i.test(value)) { status.textContent = 'Enter a hex color such as #abc or #aabbcc'; return; }
      value = value.toLowerCase();
      if (value.length === 4) value = `#${[...value.slice(1)].map((digit) => digit.repeat(2)).join('')}`;
      picker.value = value; output.textContent = value;
      rgb.textContent = `RGB ${[1, 3, 5].map((index) => parseInt(value.slice(index, index + 2), 16)).join(', ')}`;
      status.textContent = '';
    };
    picker.addEventListener('input', () => { hex.value = picker.value; update(picker.value); });
    hex.addEventListener('input', () => update(hex.value));
    update(picker.value);
  });

  document.querySelectorAll('[data-rich-timer]').forEach((card) => {
    const duration = card.querySelector('[data-timer-duration]');
    const value = card.querySelector('.rich-value');
    const status = card.querySelector('[data-timer-status]');
    const start = card.querySelector('[data-timer-start]');
    const pause = card.querySelector('[data-timer-pause]');
    const reset = card.querySelector('[data-timer-reset]');
    let remaining = Number(card.dataset.richTimer) * 1000;
    let deadline = 0;
    let interval = null;
    const update = () => {
      if (interval !== null) remaining = Math.max(0, deadline - Date.now());
      const seconds = Math.ceil(remaining / 1000);
      value.textContent = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60].map((part) => String(part).padStart(2, '0')).join(':');
      if (remaining === 0 && interval !== null) { clearInterval(interval); interval = null; duration.disabled = false; status.textContent = 'Timer finished'; }
    };
    const resetDuration = () => {
      const seconds = Number(duration.value);
      if (!Number.isInteger(seconds) || seconds < 1 || seconds > 604800) { status.textContent = 'Enter 1 to 604800 seconds'; return false; }
      remaining = seconds * 1000; update(); return true;
    };
    duration.addEventListener('input', () => { if (interval === null && resetDuration()) status.textContent = 'Duration updated'; });
    start.addEventListener('click', () => {
      if (interval !== null) return;
      if (remaining === 0 && !resetDuration()) return;
      if (!duration.validity.valid || !duration.value) { status.textContent = 'Enter 1 to 604800 seconds'; return; }
      duration.disabled = true; status.textContent = 'Timer running'; deadline = Date.now() + remaining; interval = setInterval(update, 250); update();
    });
    pause.addEventListener('click', () => {
      if (interval === null) return;
      update();
      if (interval !== null) { clearInterval(interval); interval = null; duration.disabled = false; status.textContent = 'Timer paused'; }
    });
    reset.addEventListener('click', () => {
      clearInterval(interval); interval = null; duration.disabled = false;
      if (resetDuration()) status.textContent = 'Timer reset';
    });
  });
}
