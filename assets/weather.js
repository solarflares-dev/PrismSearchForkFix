document.querySelectorAll('.weather-hourly').forEach((chart) => {
  const detail = chart.querySelector('.weather-detail');
  const points = chart.querySelectorAll('.weather-point');
  const showPoint = (point) => {
    points.forEach((item) => item.classList.toggle('is-active', item === point));
    detail.textContent = point.dataset.detail;
  };
  points.forEach((point) => {
    point.addEventListener('pointerenter', () => showPoint(point));
    point.addEventListener('focus', () => showPoint(point));
    point.addEventListener('click', () => showPoint(point));
    point.addEventListener('keydown', (event) => {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        showPoint(point);
      }
    });
  });
});
