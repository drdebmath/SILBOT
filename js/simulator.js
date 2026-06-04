(function (SILBOT) {
  const { SPHERE_RADIUS, CHANNEL_COLORS, BLOCK } = SILBOT.Config;
  const { key, gridToWorld } = SILBOT.Lattice;

  class Simulator {
    constructor({ scene, cavityMap }) {
      this.scene = scene;
      this.cavityMap = cavityMap;
      this.agents = [];
      
      this.occupancyMap = new Map();
      this.wallMap = new Set();
      this.reservationMap = new Map(); 

      this.funnels = [];
      this.funnelMeshes = []; 
      this.isAutoFilling = false;
      this.spawnTimer = 0;
      this.solidifiedCount = 0;
      this.logger = () => {}; 
      this.sphereGeo = new THREE.SphereGeometry(SPHERE_RADIUS, 16, 16);
      this.funnelGeo = new THREE.ConeGeometry(0.8, 1.5, 16);
      this.funnelGeo.rotateX(Math.PI);
      this.funnelMat = new THREE.MeshStandardMaterial({ color: 0x333333, metalness: 0.8 });
    }

    setLogger(loggerFunc) { this.logger = loggerFunc; }

    placeFunnelAtNode(node) {
      if (this.funnels.some(f => f.x === node.x && f.z === node.z)) return;
      this.funnels.push(node);
      const funnelMesh = new THREE.Mesh(this.funnelGeo, this.funnelMat);
      const funnelPos = gridToWorld(node.x, node.y, node.z);
      funnelMesh.position.set(funnelPos.x, funnelPos.y + 1.8, funnelPos.z);
      this.scene.add(funnelMesh);
      this.funnelMeshes.push(funnelMesh);
      this.logger(`Funnel placed at Grid(${node.x}, ${node.y}, ${node.z})`);
    }

    removeFunnels() {
      this.funnelMeshes.forEach(mesh => this.scene.remove(mesh));
      this.funnelMeshes = [];
      this.funnels = [];
      this.logger("All funnels removed.");
    }

    toggleAutoFill(state) { this.isAutoFilling = state; }

    createAgentAt(x, y, z) {
      const agentKey = key(x, y, z);
      const color = CHANNEL_COLORS[Math.floor(Math.random() * CHANNEL_COLORS.length)];
      const agent = new SILBOT.Agent({
        x, y, z, color, sphereGeo: this.sphereGeo, scene: this.scene, simulator: this
      });
      this.occupancyMap.set(agentKey, agent);
      this.agents.push(agent);
      return agent;
    }

    isAdjacentToSolid(x, y, z) {
        const ADJ = [
            [0,-1,0], [0,1,0], [1,0,0], [-1,0,0], [0,0,1], [0,0,-1],
            [1,-1,0], [-1,-1,0], [0,-1,1], [0,-1,-1],
            [-1,1,0], [1,1,0], [0,1,1], [0,1,-1] 
        ];
        for (const [dx, dy, dz] of ADJ) {
            const nx = x + dx, ny = y + dy, nz = z + dz;
            const nKey = key(nx, ny, nz);
            
            if (this.wallMap.has(nKey)) return true;
            if (ny < BLOCK.height && nx >= 0 && nx <= BLOCK.width && nz >= 0 && nz <= BLOCK.depth) {
                if (!this.cavityMap.has(nKey)) return true; 
            }
        }
        return false;
    }

    findBestImmediateStep(agent) {
        let bestEmptyDown = [], bestOccupiedDown = [];
        let bestEmptySide = [], bestOccupiedSide = [];
        let bestEmptyUp = [], bestOccupiedUp = [];
        let isTrafficJam = false;

        // Categorized Moves
        const DOWN = [[0, -1, 0], [0, -1, 1], [0, -1, -1], [1, -1, 0], [-1, -1, 0]];
        const SIDE = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];
        const UP   = [[0, 1, 0], [0, 1, 1], [0, 1, -1], [1, 1, 0], [-1, 1, 0]];

        const evaluateMove = (dx, dy, dz) => {
            const nx = agent.x + dx, ny = agent.y + dy, nz = agent.z + dz;
            const nKey = key(nx, ny, nz);

            if (nKey === agent.lastNodeKey) return null; // Prevent backward loops
            if (this.wallMap.has(nKey)) return null;     // Prevent phasing through walls

            const isAir = ny >= BLOCK.height && nx >= 0 && nx <= BLOCK.width && nz >= 0 && nz <= BLOCK.depth;
            if (!this.cavityMap.has(nKey) && !isAir) return null; // Must be valid cavity
            if (!this.isAdjacentToSolid(nx, ny, nz) && ny < BLOCK.height) return null; // Must hug walls

            if (this.reservationMap.has(nKey)) {
                isTrafficJam = true; 
                return null;
            }

            if (this.occupancyMap.has(nKey)) {
                const occupant = this.occupancyMap.get(nKey);
                // MUST NOT target particles currently animating. Wait for them to finish.
                if (!occupant.isIdle()) {
                    isTrafficJam = true;
                    return null;
                }
                return { x: nx, y: ny, z: nz, key: nKey, isEmpty: false };
            }

            return { x: nx, y: ny, z: nz, key: nKey, isEmpty: true };
        };

        // Scan all directions
        for (const [dx, dy, dz] of DOWN) {
            const move = evaluateMove(dx, dy, dz);
            if (move) { move.isEmpty ? bestEmptyDown.push(move) : bestOccupiedDown.push(move); }
        }
        for (const [dx, dy, dz] of SIDE) {
            const move = evaluateMove(dx, dy, dz);
            if (move) { move.isEmpty ? bestEmptySide.push(move) : bestOccupiedSide.push(move); }
        }
        for (const [dx, dy, dz] of UP) {
            const move = evaluateMove(dx, dy, dz);
            if (move) { move.isEmpty ? bestEmptyUp.push(move) : bestOccupiedUp.push(move); }
        }

        const pickRandom = (arr) => arr.length > 0 ? arr[Math.floor(Math.random() * arr.length)] : null;

        // --- THE STRICT PRIORITY SYSTEM ---
        let move;

        // Priority 1: Empty Bottom Nodes
        move = pickRandom(bestEmptyDown);
        if (move) return { move, isTrafficJam: false };

        // Priority 2: Empty Side Nodes
        move = pickRandom(bestEmptySide);
        if (move) return { move, isTrafficJam: false };

        // Priority 3: Push Bottom Nodes (Forces downward chain reactions)
        move = pickRandom(bestOccupiedDown);
        if (move) return { move, isTrafficJam: false };

        // Priority 4: Push Side Nodes
        move = pickRandom(bestOccupiedSide);
        if (move) return { move, isTrafficJam: false };

        // Priority 5: Empty Up Nodes (Avoid upward movement unless floor is full)
        move = pickRandom(bestEmptyUp);
        if (move) return { move, isTrafficJam: false };
        
        // Priority 6: Push Up Nodes (Absolute last resort)
        move = pickRandom(bestOccupiedUp);
        if (move) return { move, isTrafficJam: false };

        return { move: null, isTrafficJam };
    }

    pushAgent(agent) {
        if (!agent.isIdle()) return;
        const result = this.findBestImmediateStep(agent);
        
        if (result.move) {
            this.reservationMap.set(result.move.key, agent);
            agent.beginExpansion(result.move.x, result.move.y, result.move.z);
        } else if (!result.isTrafficJam) {
            // Trapped perfectly by walls. No traffic to wait for. Become wall.
            this.makeSolid(agent);
        }
    }

    injectParticle(funnelNode) {
      const spawnY = funnelNode.y + 1;
      const spawnKey = key(funnelNode.x, spawnY, funnelNode.z);
      
      if (this.wallMap.has(spawnKey)) return;

      if (this.occupancyMap.has(spawnKey)) {
          const blocker = this.occupancyMap.get(spawnKey);
          if (blocker && blocker.isIdle()) this.pushAgent(blocker);
          return;
      }
      
      if (this.reservationMap.has(spawnKey)) return;

      const agent = this.createAgentAt(funnelNode.x, spawnY, funnelNode.z);
      if (agent) {
          this.pushAgent(agent);
      }
    }

    makeSolid(agent) {
      if (agent.state !== SILBOT.AgentState.CONTRACTED && agent.state !== SILBOT.AgentState.SOLIDIFIED) {
         this.reservationMap.delete(key(agent.targetX, agent.targetY, agent.targetZ));
      }

      agent.solidify();
      const agentKey = key(agent.x, agent.y, agent.z);
      this.cavityMap.delete(agentKey);
      this.wallMap.add(agentKey);
      
      if (this.occupancyMap.get(agentKey) === agent) {
          this.occupancyMap.delete(agentKey);
      }
      
      this.agents = this.agents.filter(a => a !== agent);
      this.solidifiedCount++;

      if (this.solidifiedCount % 10 === 0) {
          this.logger(`Milestone: ${this.solidifiedCount} particles packed into the cavity.`);
      }
    }

    update(deltaTime) {
      if (this.isAutoFilling && this.funnels.length > 0) {
          this.spawnTimer += deltaTime;
          if (this.spawnTimer >= 0.2) { 
            this.spawnTimer = 0;
            this.funnels.forEach(f => this.injectParticle(f));
          }
      }

      [...this.agents].forEach((a) => a.update(deltaTime));
    }
  }

  SILBOT.Simulator = Simulator;
})(window.SILBOT);