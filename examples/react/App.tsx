import './style.css';
import {useState} from 'react';

export default function App() {
  const [count, setCount] = useState(0);
  return <main><h1 className="text-3xl font-bold">React preview</h1>
    <button onClick={() => setCount(count + 1)}>Count {count}</button></main>;
}
