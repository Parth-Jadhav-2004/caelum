// The sky and river share the photograph's coordinate system at every crop.
export default function Scene() {
  return (
    <div className="scene" aria-hidden="true">
      <div className="sky" />
      <div className="orbit">
        <div className="moon" />
        <div className="sun" />
      </div>
      <div className="hills" />
      <svg
        className="water"
        viewBox="0 843.75 2000 281.25"
        preserveAspectRatio="none"
      >
        <defs>
          <clipPath id="river">
            <path d="M1180 846L1350 851 1310 875 1400 906 1340 943 1375 1008 1210 1040 1120 1125H470L860 976 1120 942 970 899 1260 879Z" />
          </clipPath>
        </defs>
        <g clipPath="url(#river)">
          {Array.from({ length: 36 }, (_, i) => (
            <path
              key={i}
              d={`M270 ${850 + i * 8}h1370`}
              stroke={i % 3 ? "white" : "black"}
              strokeWidth={1 + (i % 4)}
              strokeDasharray={`${8 + (i % 6) * 5} 61 5 ${86 - (i % 6) * 5}`}
              style={{
                animationDuration: 4 + (i % 7) + "s",
                animationDelay: -i * 1.7 + "s",
              }}
            />
          ))}
        </g>
      </svg>
    </div>
  );
}
