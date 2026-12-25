export default function render(root: HTMLElement) {
  const title = document.createElement('h1');
  title.textContent = 'DOM preview';
  root.append(title);
}
