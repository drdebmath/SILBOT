(function (SILBOT) {
  const { AGENT_SPEED, COLORS } = SILBOT.Config;
  const { gridToWorld, key, easeInOutCubic } = SILBOT.Lattice;

  const State = Object.freeze({
    CONTRACTED: 'CONTRACTED', 
    EXPANDING: 'EXPANDING', 
    WAITING: 'WAITING', 
    CONTRACTING: 'CONTRACTING', 
    SOLIDIFIED: 'SOLIDIFIED'
  });

  class Agent {
    constructor({ x, y, z, color, sphereGeo, scene, simulator }) {
      this.x = x; this.y = y; this.z = z;
      this.sourceX = x; this.sourceY = y; this.sourceZ = z;
      this.targetX = x; this.targetY = y; this.targetZ = z;
      
      this.lastNodeKey = null; 
      this.state = State.CONTRACTED;
      this.progress = 0;
      this.simulator = simulator;
      this.scene = scene;

      this.material = new THREE.MeshStandardMaterial({ color: color, roughness: 0.2, metalness: 0.3 });
      this.mesh = new THREE.Mesh(sphereGeo, this.material);
      this.group = new THREE.Group();
      this.group.add(this.mesh);
      this.group.position.copy(gridToWorld(x, y, z));
      scene.add(this.group);
    }

    isIdle() { return this.state === State.CONTRACTED; }

    beginExpansion(targetX, targetY, targetZ) {
      if (this.state !== State.CONTRACTED) return false;
      
      this.targetX = targetX; this.targetY = targetY; this.targetZ = targetZ;
      this.sourceX = this.x; this.sourceY = this.y; this.sourceZ = this.z;
      this.progress = 0;
      this.state = State.EXPANDING;
      return true;
    }

    solidify() {
      this.state = State.SOLIDIFIED;
      this.material.color.setHex(COLORS.wall);
      this.material.roughness = 0.9;
      this.material.metalness = 0.1;
      this.mesh.scale.set(1, 1, 1);
      this.group.position.copy(gridToWorld(this.x, this.y, this.z));
    }

    update(deltaTime) {
      if (this.state === State.SOLIDIFIED) return;
      this.advancePhase(deltaTime);
      this.renderPose();
    }

    advancePhase(deltaTime) {
      if (this.state === State.CONTRACTED) return;
      
      if (this.state === State.WAITING) {
         const targetKey = key(this.targetX, this.targetY, this.targetZ);
         const occupant = this.simulator.occupancyMap.get(targetKey);

         // DEADLOCK FIX: If the particle we pushed got trapped and solidified into a wall, 
         // we can no longer move there. Abort and retract tail back to source.
         if (this.simulator.wallMap.has(targetKey)) {
             this.targetX = this.sourceX;
             this.targetY = this.sourceY;
             this.targetZ = this.sourceZ;
             this.state = State.CONTRACTING;
             this.progress = 0;
             return;
         }
         
         // If node is vacated by B, A contracts into it
         if (!occupant || occupant === this) {
             this.state = State.CONTRACTING;
             this.progress = 0;
             this.simulator.occupancyMap.delete(key(this.sourceX, this.sourceY, this.sourceZ));
             this.simulator.occupancyMap.set(targetKey, this);
         } else if (occupant.isIdle()) {
             // If B is stuck and idle, keep triggering B to move
             this.simulator.pushAgent(occupant);
         }
         return;
      }

      this.progress += deltaTime * AGENT_SPEED * 2.0; 
      if (this.progress < 1.0) return;

      if (this.state === State.EXPANDING) {
        this.progress = 1.0;
        const targetKey = key(this.targetX, this.targetY, this.targetZ);
        const occupant = this.simulator.occupancyMap.get(targetKey);

        if (occupant && occupant !== this) {
            // A touches B! Enter WAITING state and trigger B's movement
            this.state = State.WAITING;
            if (occupant.isIdle()) {
                this.simulator.pushAgent(occupant);
            }
        } else {
            // Space is free, pull tail in immediately
            this.state = State.CONTRACTING;
            this.progress = 0;
            this.simulator.occupancyMap.delete(key(this.sourceX, this.sourceY, this.sourceZ));
            this.simulator.occupancyMap.set(targetKey, this);
        }
      } else if (this.state === State.CONTRACTING) {
        this.progress = 1.0;
        this.state = State.CONTRACTED;
        
        this.lastNodeKey = key(this.sourceX, this.sourceY, this.sourceZ);
        this.x = this.targetX;
        this.y = this.targetY;
        this.z = this.targetZ;
        
        // GRAVITY CHECK: Only continue moving autonomously if falling downwards.
        // If it hits a flat surface, it stops completely and waits for a push.
        const DOWN_MOVES = [[0, -1, 0], [0, -1, 1], [0, -1, -1], [1, -1, 0], [-1, -1, 0]];
        let canFall = false;
        for (const [dx, dy, dz] of DOWN_MOVES) {
            const dKey = key(this.x + dx, this.y + dy, this.z + dz);
            if (this.simulator.cavityMap.has(dKey) && !this.simulator.wallMap.has(dKey) && !this.simulator.occupancyMap.has(dKey)) {
                canFall = true;
                break;
            }
        }
        
        if (canFall) {
            this.simulator.pushAgent(this);
        }
      }
    }

    renderPose() {
      const start = gridToWorld(this.sourceX, this.sourceY, this.sourceZ);
      const end = gridToWorld(this.targetX, this.targetY, this.targetZ);
      const distance = start.distanceTo(end);

      if (this.state === State.EXPANDING) {
        const eased = easeInOutCubic(this.progress);
        this.stretch(start, end, eased * 0.5, eased, distance);
      } else if (this.state === State.WAITING) {
        this.stretch(start, end, 0.5, 1.0, distance);
      } else if (this.state === State.CONTRACTING) {
        const eased = easeInOutCubic(this.progress);
        this.stretch(start, end, 0.5 + eased * 0.5, 1 - eased, distance);
      } else { 
        const pos = gridToWorld(this.x, this.y, this.z);
        this.group.position.copy(pos);
        this.mesh.scale.set(1, 1, 1);
        this.group.rotation.set(0, 0, 0);
      }
    }

    stretch(start, end, lerpT, stretchT, distance) {
      const pos = new THREE.Vector3().lerpVectors(start, end, lerpT);
      this.group.position.copy(pos);
      if (distance > 0.01) this.group.lookAt(end);
      const stretchZ = 1 + distance * stretchT;
      const squeezeXY = 1 - stretchT * 0.15;
      this.mesh.scale.set(squeezeXY, squeezeXY, stretchZ);
    }
  }

  SILBOT.Agent = Agent;
  SILBOT.AgentState = State;
})(window.SILBOT);